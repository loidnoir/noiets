use std::{
    fs::File,
    io::{self, Read, Write},
    path::Path,
};

use gpui::{ClipboardEntry, ClipboardItem};
use image::{ExtendedColorType, ImageEncoder, ImageFormat, codecs::png::PngEncoder};

use crate::raster::{MAX_IMAGE_BYTES, decode};

pub(super) fn image(item: &ClipboardItem) -> Option<(Vec<u8>, String)> {
    if let Some(path) = item.entries().iter().find_map(|entry| match entry {
        ClipboardEntry::ExternalPaths(paths) => paths.paths().first(),
        _ => None,
    }) {
        return finder_image(path);
    }
    item.entries().iter().find_map(|entry| match entry {
        ClipboardEntry::Image(image) => {
            let format = ImageFormat::from_extension(image.format.extension())?;
            let (mut image, orientation) = decode(&image.bytes, Some(format), true)?;
            image.apply_orientation(orientation);
            let pixels = image.into_rgba8();
            let mut png = BoundedPng(Vec::new());
            PngEncoder::new(&mut png)
                .write_image(
                    &pixels,
                    pixels.width(),
                    pixels.height(),
                    ExtendedColorType::Rgba8,
                )
                .ok()?;
            Some((png.0, "png".to_owned()))
        }
        _ => None,
    })
}

fn finder_image(path: &Path) -> Option<(Vec<u8>, String)> {
    if !path.is_absolute() {
        return None;
    }
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    let format = match extension.as_str() {
        "png" => ImageFormat::Png,
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "webp" => ImageFormat::WebP,
        "gif" => ImageFormat::Gif,
        "bmp" => ImageFormat::Bmp,
        "tif" | "tiff" => ImageFormat::Tiff,
        _ => return None,
    };
    let max = MAX_IMAGE_BYTES as u64;
    let metadata = path.symlink_metadata().ok()?;
    if !metadata.is_file() || metadata.len() > max {
        return None;
    }
    let file = open_file(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > max {
        return None;
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(max + 1).read_to_end(&mut bytes).ok()?;
    decode(&bytes, Some(format), false)?;
    Some((bytes, extension))
}

#[cfg(any(target_vendor = "apple", target_os = "linux"))]
fn open_file(path: &Path) -> io::Result<File> {
    use rustix::fs::{Mode, OFlags, open};
    Ok(open(
        path,
        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::NOCTTY,
        Mode::empty(),
    )?
    .into())
}

#[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
fn open_file(path: &Path) -> io::Result<File> {
    File::open(path)
}

struct BoundedPng(Vec<u8>);

impl Write for BoundedPng {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_IMAGE_BYTES - self.0.len() {
            return Err(io::Error::from(io::ErrorKind::FileTooLarge));
        }
        self.0.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
