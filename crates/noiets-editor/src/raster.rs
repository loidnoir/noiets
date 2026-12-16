use std::{io::Cursor, sync::Arc};

use gpui::RenderImage;
use image::{
    AnimationDecoder, DynamicImage, Frame, ImageDecoder, ImageFormat, ImageReader, Limits,
    codecs::png::PngDecoder, metadata::Orientation,
};

pub(super) const MAX_IMAGE_BYTES: usize = 32 * 1024 * 1024;
const MAX_EDGE: u32 = 16_384;
const MAX_PIXELS: u64 = 32 * 1024 * 1024;
const DECODE_BUDGET: u64 = 128 * 1024 * 1024;
const PREVIEW_EDGE: u32 = 2048;

pub(crate) fn preview(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let (mut image, orientation) = decode(bytes, None, true)?;
    if image.width().max(image.height()) > PREVIEW_EDGE {
        image = image.thumbnail(PREVIEW_EDGE, PREVIEW_EDGE);
    }
    image.apply_orientation(orientation);
    let mut pixels = image.into_rgba8();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new([Frame::new(pixels)])))
}

pub(super) fn decode(
    bytes: &[u8],
    expected: Option<ImageFormat>,
    read_orientation: bool,
) -> Option<(DynamicImage, Orientation)> {
    if bytes.len() > MAX_IMAGE_BYTES {
        return None;
    }
    let format = image::guess_format(bytes).ok()?;
    if expected.is_some_and(|expected| format != expected) {
        return None;
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_EDGE);
    limits.max_image_height = Some(MAX_EDGE);
    limits.max_alloc = Some(DECODE_BUDGET);
    let cursor = Cursor::new(bytes);
    match format {
        ImageFormat::Png => {
            let mut decoder = PngDecoder::with_limits(cursor, limits.clone()).ok()?;
            if decoder.is_apng().ok()? {
                let (width, height) = decoder.dimensions();
                if !bounded_dimensions(width, height) {
                    return None;
                }
                let orientation = orientation(&mut decoder, read_orientation)?;
                let frame = decoder.apng().ok()?.into_frames().next()?.ok()?;
                return Some((frame.into_buffer().into(), orientation));
            }
            decode_static(decoder, limits, read_orientation)
        }
        ImageFormat::WebP => {
            check_webp(bytes)?;
            let decoder = image::codecs::webp::WebPDecoder::new(cursor).ok()?;
            let (width, height) = decoder.dimensions();
            if u64::from(width) * u64::from(height) > DECODE_BUDGET / 8 {
                return None;
            }
            decode_static(decoder, limits, read_orientation)
        }
        ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::Bmp | ImageFormat::Tiff => {
            let mut reader = ImageReader::with_format(cursor, format);
            reader.limits(limits.clone());
            decode_static(reader.into_decoder().ok()?, limits, read_orientation)
        }
        _ => None,
    }
}

fn bounded_dimensions(width: u32, height: u32) -> bool {
    (1..=MAX_EDGE).contains(&width)
        && (1..=MAX_EDGE).contains(&height)
        && u64::from(width) * u64::from(height) <= MAX_PIXELS
}

fn orientation(decoder: &mut impl ImageDecoder, read_orientation: bool) -> Option<Orientation> {
    if read_orientation {
        decoder.orientation().ok()
    } else {
        Some(Orientation::NoTransforms)
    }
}

fn decode_static(
    mut decoder: impl ImageDecoder,
    mut limits: Limits,
    read_orientation: bool,
) -> Option<(DynamicImage, Orientation)> {
    let (width, height) = decoder.dimensions();
    if !bounded_dimensions(width, height) {
        return None;
    }
    limits.reserve(decoder.total_bytes()).ok()?;
    decoder.set_limits(limits).ok()?;
    let orientation = orientation(&mut decoder, read_orientation)?;
    Some((DynamicImage::from_decoder(decoder).ok()?, orientation))
}

fn check_webp(bytes: &[u8]) -> Option<()> {
    let riff_size = u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?) as usize;
    if riff_size.checked_add(8)? != bytes.len() {
        return None;
    }
    let mut chunks = bytes.get(12..)?;
    while !chunks.is_empty() {
        let (kind, data) = webp_chunk(&mut chunks)?;
        match kind {
            b"VP8 " => {
                vp8_dimensions(data)?;
            }
            b"ANMF" => {
                let dimension =
                    |bytes: [u8; 3]| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0]) + 1;
                let expected = (
                    dimension(data.get(6..9)?.try_into().ok()?),
                    dimension(data.get(9..12)?.try_into().ok()?),
                );
                let mut frame = data.get(16..)?;
                let (mut kind, mut data) = webp_chunk(&mut frame)?;
                if kind == b"ALPH" {
                    (kind, data) = webp_chunk(&mut frame)?;
                    if kind != b"VP8 " {
                        return None;
                    }
                }
                match kind {
                    b"VP8 " if vp8_dimensions(data)? == expected => (),
                    b"VP8L" => (),
                    _ => return None,
                }
            }
            _ => (),
        }
    }
    Some(())
}

fn webp_chunk<'a>(chunks: &mut &'a [u8]) -> Option<(&'a [u8], &'a [u8])> {
    let (header, rest) = chunks.split_at_checked(8)?;
    let size = u32::from_le_bytes(header[4..8].try_into().ok()?) as usize;
    let data = rest.get(..size)?;
    *chunks = rest.get(size.checked_add(size % 2)?..)?;
    Some((&header[..4], data))
}

fn vp8_dimensions(data: &[u8]) -> Option<(u32, u32)> {
    let dimension = |bytes: [u8; 2]| u32::from(u16::from_le_bytes(bytes) & 0x3fff);
    let width = dimension(data.get(6..8)?.try_into().ok()?);
    let height = dimension(data.get(8..10)?.try_into().ok()?);
    bounded_dimensions(width, height).then_some((width, height))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage, Rgba, RgbaImage, codecs::gif::GifEncoder};

    #[test]
    fn preview_uses_bgra_and_fits_within_2048_pixels() {
        let mut bytes = Cursor::new(Vec::new());
        RgbaImage::from_pixel(4100, 2050, Rgba([0x30, 0x20, 0x10, 0x80]))
            .write_to(&mut bytes, ImageFormat::Png)
            .unwrap();
        let image = preview(bytes.get_ref()).unwrap();
        assert_eq!(image.size(0).width.0, 2048);
        assert_eq!(image.size(0).height.0, 1024);
        assert_eq!(&image.as_bytes(0).unwrap()[..4], &[0x10, 0x20, 0x30, 0x80]);
    }

    #[test]
    fn preview_applies_jpeg_exif_orientation() {
        let mut jpeg = Cursor::new(Vec::new());
        RgbImage::from_pixel(3, 2, Rgb([50, 60, 70]))
            .write_to(&mut jpeg, ImageFormat::Jpeg)
            .unwrap();
        let mut bytes = jpeg.into_inner();
        let exif = b"Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
        let mut segment = vec![0xff, 0xe1];
        segment.extend(((exif.len() + 2) as u16).to_be_bytes());
        segment.extend(exif);
        bytes.splice(2..2, segment);
        let preview = preview(&bytes).unwrap();
        assert_eq!(preview.size(0).width.0, 2);
        assert_eq!(preview.size(0).height.0, 3);
    }

    #[test]
    fn preview_only_decodes_the_first_frame() {
        let mut bytes = Vec::new();
        {
            let mut encoder = GifEncoder::new(&mut bytes);
            for color in [Rgba([255, 0, 0, 255]), Rgba([0, 255, 0, 255])] {
                encoder
                    .encode_frame(Frame::new(RgbaImage::from_pixel(2, 1, color)))
                    .unwrap();
            }
        }
        let image = preview(&bytes).unwrap();
        assert_eq!(image.frame_count(), 1);
        assert_eq!(image.as_bytes(0).unwrap(), &[0, 0, 255, 255].repeat(2));
    }

    #[test]
    fn preview_accepts_webp_and_bmp_and_rejects_truncated_webp() {
        for format in [ImageFormat::WebP, ImageFormat::Bmp] {
            let mut bytes = Cursor::new(Vec::new());
            RgbImage::from_pixel(2, 1, Rgb([0x30, 0x20, 0x10]))
                .write_to(&mut bytes, format)
                .unwrap();
            let image = preview(bytes.get_ref()).unwrap();
            assert_eq!(
                image.as_bytes(0).unwrap(),
                &[0x10, 0x20, 0x30, 255].repeat(2)
            );
            if format == ImageFormat::WebP {
                let mut bytes = bytes.into_inner();
                bytes.pop();
                assert!(preview(&bytes).is_none());
            }
        }
    }

    #[test]
    fn preview_rejects_out_of_bounds_gif_canvas() {
        let mut bytes = Vec::new();
        GifEncoder::new(&mut bytes)
            .encode_frame(Frame::new(RgbaImage::from_pixel(1, 1, Rgba([0; 4]))))
            .unwrap();
        assert!(preview(&bytes).is_some());
        for dimensions in [[0xff, 0x7f, 1, 0], [0, 32, 0, 32]] {
            bytes[6..10].copy_from_slice(&dimensions);
            assert!(preview(&bytes).is_none());
        }
    }
}
