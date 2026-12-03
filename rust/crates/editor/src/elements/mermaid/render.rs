use std::{
    collections::HashMap,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, LazyLock, Mutex},
    time::Duration,
};

use gpui::{RenderImage, px, size, swap_rgba_pa_to_bgra};
use merman::svg::{
    HostMeasurementResult, HostTextMeasurement, HostTextMeasurementError,
    HostTextMeasurementRequest, HostTextMeasurer, MeasurementProfileId, RenderResourcePolicy,
    ResourceLimitId, SvgPipeline, TextMeasurementOperation, TextMeasurementPhase,
    TextMeasurementPolicy, TextMeasurementProfileIdentity, TextMetrics,
};
use merman::{
    MermaidEngine, OperationControl, RenderOutput, RenderRequest, Renderer,
    SourcePresentationConfig, SvgEnvironment, SvgRequest,
};
use resvg::tiny_skia::{Pixmap, Transform};
use serde_json::json;

use super::{GeneratedImage, GeneratedKey, MAX_SOURCE_BYTES};
use crate::fonts::{self, SF_PRO};

const DEADLINE: Duration = Duration::from_millis(900);
const MAX_EDGES: usize = 250;
const MAX_MODEL_ITEMS: usize = 1024;
const MAX_SVG_BYTES: usize = 2 * 1024 * 1024;
const MAX_PIXELS: f32 = 4_000_000.;
const MAX_EDGE: f32 = 8192.;
const MAX_MEASUREMENTS: usize = 4096;
const MAX_LABEL_BYTES: usize = 1024;
const PLATFORM_FAMILIES: &[&str] = if cfg!(target_os = "macos") {
    &[SF_PRO, ".SF NS", "Helvetica Neue", "Helvetica"]
} else if cfg!(target_os = "windows") {
    &["Segoe UI", "Arial"]
} else {
    &["Noto Sans", "DejaVu Sans", "Liberation Sans"]
};

struct Fonts {
    db: Arc<usvg::fontdb::Database>,
    default: String,
}

static FONTS: LazyLock<Fonts> = LazyLock::new(|| {
    let mut db = usvg::fontdb::Database::new();
    db.load_system_fonts();
    for bytes in fonts::bundled_fonts() {
        db.load_font_data(bytes.to_vec());
    }
    let default = PLATFORM_FAMILIES
        .iter()
        .copied()
        .find(|family| has_family(&db, family))
        .unwrap_or("Libron")
        .to_owned();
    db.set_sans_serif_family(&default);
    Fonts {
        db: Arc::new(db),
        default,
    }
});

fn has_family(db: &usvg::fontdb::Database, family: &str) -> bool {
    db.query(&usvg::fontdb::Query {
        families: &[usvg::fontdb::Family::Name(family)],
        ..Default::default()
    })
    .is_some()
}

fn options(requested_family: Option<&str>) -> usvg::Options<'static> {
    let fonts = &*FONTS;
    let family = requested_family
        .filter(|family| has_family(&fonts.db, family))
        .unwrap_or(&fonts.default);
    usvg::Options {
        fontdb: fonts.db.clone(),
        font_family: family.to_owned(),
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    }
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
struct Label {
    family: String,
    weight: String,
    style: String,
    size: u32,
    text: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Bounds {
    advance: f32,
    left: f32,
    right: f32,
    height: f32,
}

static MEASUREMENTS: LazyLock<Mutex<HashMap<Label, Bounds>>> = LazyLock::new(Default::default);

struct Measure(Arc<usvg::Options<'static>>);

impl Measure {
    fn bounds(&self, label: Label) -> Result<Bounds, HostTextMeasurementError> {
        if let Some(bounds) = MEASUREMENTS
            .lock()
            .ok()
            .and_then(|cache| cache.get(&label).copied())
        {
            return Ok(bounds);
        }
        let value = probe_text(&self.0, &label)?;
        if let Ok(mut cache) = MEASUREMENTS.lock() {
            if cache.len() >= MAX_MEASUREMENTS {
                cache.clear();
            }
            cache.insert(label, value);
        }
        Ok(value)
    }
}

fn escape(source: &str) -> String {
    source
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn probe_text(
    options: &usvg::Options<'_>,
    label: &Label,
) -> Result<Bounds, HostTextMeasurementError> {
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"><text xml:space="preserve" text-decoration="underline" font-family="{}" font-size="{}" font-weight="{}" font-style="{}">{}</text></svg>"#,
        escape(&label.family),
        f32::from_bits(label.size),
        escape(&label.weight),
        escape(&label.style),
        escape(&label.text)
    );
    let tree = usvg::Tree::from_str(&svg, options)
        .map_err(|error| HostTextMeasurementError::new(error.to_string()))?;
    let Some(usvg::Node::Text(text)) = tree.root().children().first() else {
        return Ok(Bounds {
            advance: 0.,
            left: 0.,
            right: 0.,
            height: 0.,
        });
    };
    let advance = text
        .layouted()
        .iter()
        .filter_map(|span| span.underline.as_ref())
        .map(|path| path.data().bounds().width())
        .sum();
    let bounds = text.bounding_box();
    Ok(Bounds {
        advance,
        left: bounds.left(),
        right: bounds.right(),
        height: bounds.height(),
    })
}

impl HostTextMeasurer for Measure {
    fn measure(&self, request: HostTextMeasurementRequest<'_>) -> HostMeasurementResult {
        use TextMeasurementOperation::*;
        if request.text.len() > MAX_LABEL_BYTES
            || request.text.contains(['\n', '\r', '<'])
            || matches!(
                request.operation,
                CreateTextBBoxYOffset
                    | CreateTextMiddleBBoxYOffset
                    | RawBBoxYOffset
                    | RawMiddleBBoxYOffset
                    | RawHangingBBoxYOffset
            )
        {
            return Ok(None);
        }
        let font_size = request.style.font_size as f32;
        let family = request
            .style
            .font_family
            .as_deref()
            .unwrap_or(&self.0.font_family);
        if !(0.5..=512.).contains(&font_size) || family.len() > MAX_LABEL_BYTES {
            return Ok(None);
        }
        let bounds = self.bounds(Label {
            family: family.to_owned(),
            size: font_size.to_bits(),
            text: request.text.to_owned(),
            weight: request
                .style
                .font_weight
                .as_deref()
                .unwrap_or("normal")
                .to_owned(),
            style: request
                .style
                .font_style
                .as_deref()
                .unwrap_or("normal")
                .to_owned(),
        })?;
        let width = f64::from(bounds.advance);
        let height = f64::from(bounds.height);
        let metrics = TextMetrics {
            width,
            height,
            line_count: 1,
        };
        let result = match request.operation {
            ComputedLength | CanvasMeasureTextWidth => HostTextMeasurement::Length(width),
            SimpleBBoxWidth
            | RawBBoxWidth
            | TspanBBoxWidth
            | WrapProbeBBoxWidth
            | BoundingClientRectWidth => {
                HostTextMeasurement::Length(f64::from(bounds.right - bounds.left))
            }
            TspanBBoxHeight | SimpleBBoxHeight | RawBBoxHeight | HtmlLineHeight => {
                HostTextMeasurement::Length(height)
            }
            BBoxX | BBoxXWithAsciiOverhang | TitleBBoxX => HostTextMeasurement::HorizontalExtents {
                left: f64::from(bounds.left),
                right: f64::from(bounds.right),
            },
            Measure | Wrapped | MermaidCalculateTextDimensions | WrappedWithRawWidth => {
                if request.max_width.is_some_and(|max| {
                    width > max && request.text.split_whitespace().nth(1).is_some()
                }) {
                    return Ok(None);
                }
                if request.operation == WrappedWithRawWidth {
                    HostTextMeasurement::WrappedWithRawWidth {
                        metrics,
                        raw_width: Some(width),
                    }
                } else {
                    HostTextMeasurement::Metrics(metrics)
                }
            }
            _ => return Ok(None),
        };
        Ok(Some(result))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Failure {
    Limit,
    Invalid,
    Deadline,
    Panic,
}

pub(crate) fn render(key: &GeneratedKey) -> Option<GeneratedImage> {
    render_with_deadline(key, DEADLINE).ok()
}

fn render_with_deadline(key: &GeneratedKey, deadline: Duration) -> Result<GeneratedImage, Failure> {
    if key.source.len() > MAX_SOURCE_BYTES {
        return Err(Failure::Limit);
    }
    catch_unwind(AssertUnwindSafe(|| {
        let opts = Arc::new(options(key.family.as_deref()));
        let control = OperationControl::new().with_deadline(deadline);
        let svg = svg(key, opts.clone(), &control)?;
        control.checkpoint().map_err(|_| Failure::Deadline)?;
        let tree = usvg::Tree::from_str(&svg, &opts).map_err(|_| Failure::Invalid)?;
        let w = tree.size().width();
        let h = tree.size().height();
        let scale = f32::from_bits(key.scale);
        let width = (w * scale).ceil();
        let height = (h * scale).ceil();
        if !(1_f32..=MAX_EDGE).contains(&width)
            || !(1_f32..=MAX_EDGE).contains(&height)
            || width * height > MAX_PIXELS
        {
            return Err(Failure::Limit);
        }
        control.checkpoint().map_err(|_| Failure::Deadline)?;
        let mut pixmap = Pixmap::new(width as u32, height as u32).ok_or(Failure::Limit)?;
        resvg::render(
            &tree,
            Transform::from_scale(width / w, height / h),
            &mut pixmap.as_mut(),
        );
        control.checkpoint().map_err(|_| Failure::Deadline)?;
        let mut bytes = pixmap.take();
        if !bytes.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0) {
            return Err(Failure::Invalid);
        }
        for pixel in bytes.as_chunks_mut::<4>().0 {
            swap_rgba_pa_to_bgra(pixel);
        }
        let frame = image::Frame::new(
            image::RgbaImage::from_raw(width as u32, height as u32, bytes)
                .ok_or(Failure::Invalid)?,
        );
        Ok(GeneratedImage {
            image: Arc::new(RenderImage::new([frame])),
            size: size(px(w), px(h)),
            baseline: px(0.),
        })
    }))
    .map_err(|_| Failure::Panic)?
}

fn svg(
    key: &GeneratedKey,
    opts: Arc<usvg::Options<'static>>,
    control: &OperationControl,
) -> Result<String, Failure> {
    control.checkpoint().map_err(|_| Failure::Deadline)?;
    let profile = MeasurementProfileId::new("noiets-fonts").map_err(|_| Failure::Invalid)?;
    let identity =
        TextMeasurementProfileIdentity::new(profile, "0.49").map_err(|_| Failure::Invalid)?;
    let font = f32::from_bits(key.font);
    let config = SourcePresentationConfig::from_value(json!({
        "theme": if key.dark { "dark" } else { "neutral" }, "darkMode": key.dark,
        "securityLevel": "strict", "htmlLabels": false, "maxEdges": MAX_EDGES,
        "secure": ["secure", "securityLevel", "startOnLoad", "maxTextSize", "maxEdges", "htmlLabels", "suppressErrorRendering"],
        "fontFamily": opts.font_family, "fontSize": font,
        "themeVariables": { "fontFamily": opts.font_family, "fontSize": format!("{font}px") }
    }));
    let renderer =
        Renderer::new().with_presentation_engine(MermaidEngine::new().with_site_config(config));
    let policy = TextMeasurementPolicy::host_display(
        identity,
        Arc::new(Measure(opts)),
        TextMeasurementPhase::ALL,
    );
    let resources = RenderResourcePolicy::interactive()
        .with_limit(ResourceLimitId::MaxSourceBytes, MAX_SOURCE_BYTES)
        .and_then(|policy| policy.with_limit(ResourceLimitId::MaxModelItems, MAX_MODEL_ITEMS))
        .and_then(|policy| policy.with_limit(ResourceLimitId::MaxSvgBytes, MAX_SVG_BYTES))
        .map_err(|_| Failure::Limit)?;
    let request = SvgRequest {
        pipeline: Some(SvgPipeline::resvg_safe()),
        environment: SvgEnvironment::deterministic()
            .with_text_measurement_policy(policy)
            .with_resource_policy(resources),
        ..Default::default()
    };
    let output = renderer.render(RenderRequest::svg(&key.source, control.clone(), request));
    control.checkpoint().map_err(|_| Failure::Deadline)?;
    match output.map_err(|_| Failure::Invalid)? {
        RenderOutput::Svg(Some(svg)) if svg.svg().len() <= MAX_SVG_BYTES => {
            Ok(svg.svg().to_owned())
        }
        RenderOutput::Svg(Some(_)) => Err(Failure::Limit),
        _ => Err(Failure::Invalid),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elements::Generator;
    use std::time::Instant;

    static MEASUREMENT_TESTS: Mutex<()> = Mutex::new(());

    fn sample(source: &str, dark: bool) -> GeneratedKey {
        let mut key = GeneratedKey::new(
            source.into(),
            Generator::Mermaid,
            px(15.),
            Default::default(),
            2.,
            Default::default(),
        );
        key.dark = dark;
        key
    }

    #[test]
    fn renders_showcase_flowchart_and_sequence_in_both_themes() {
        let _guard = MEASUREMENT_TESTS.lock().unwrap();
        let samples: Vec<_> = include_str!("../../../../../showcase.md")
            .split("```mermaid\n")
            .skip(1)
            .map(|block| block.split_once("```").unwrap().0.trim_end())
            .collect();
        let font_load = Instant::now();
        let family = options(None).font_family;
        eprintln!(
            "Mermaid font {family}; database lookup/init {:.2?}",
            font_load.elapsed()
        );
        for (name, source) in ["flowchart", "sequence"].into_iter().zip(&samples) {
            for dark in [false, true] {
                let key = sample(source, dark);
                MEASUREMENTS.lock().unwrap().clear();
                let start = Instant::now();
                let result = render_with_deadline(&key, DEADLINE).unwrap();
                let cold = start.elapsed();
                assert!((30. ..1000.).contains(&result.size.width.as_f32()));
                assert!((30. ..1000.).contains(&result.size.height.as_f32()));
                assert_eq!(
                    result.image.size(0).width.0,
                    (result.size.width.as_f32() * 2.).ceil() as i32
                );
                let mut warm = Vec::new();
                for _ in 0..5 {
                    let start = Instant::now();
                    assert!(render(&key).is_some());
                    warm.push(start.elapsed());
                }
                warm.sort_unstable();
                eprintln!("{name}, dark={dark}: cold {cold:.2?}, warm {:.2?}", warm[2]);
            }
        }
        assert!(matches!(
            render_with_deadline(&sample(samples[2], false), DEADLINE),
            Err(Failure::Invalid)
        ));
    }

    #[test]
    fn source_cap_precedes_render_and_expired_deadline_stops_layout() {
        let long = "x".repeat(MAX_SOURCE_BYTES + 1);
        assert!(matches!(
            render_with_deadline(&sample(&long, false), Duration::ZERO),
            Err(Failure::Limit)
        ));
        let edges: String = (0..250).map(|i| format!("N{i} --> N{}\n", i + 1)).collect();
        let graph = format!("flowchart TD\n{edges}");
        assert!(matches!(
            render_with_deadline(&sample(&graph, false), Duration::from_nanos(1)),
            Err(Failure::Deadline)
        ));
    }

    #[test]
    fn measurement_cache_reuses_the_same_label_metrics() {
        let _guard = MEASUREMENT_TESTS.lock().unwrap();
        let opt = Arc::new(options(None));
        let label = Label {
            text: "a measured Mermaid test label 猫".into(),
            size: 15_f32.to_bits(),
            family: opt.font_family.clone(),
            style: "normal".into(),
            weight: "normal".into(),
        };
        let measure = Measure(opt);
        let bounds = measure.bounds(label.clone()).unwrap();
        assert!(bounds.advance > 25.);
        assert_eq!(MEASUREMENTS.lock().unwrap().get(&label), Some(&bounds));
        assert_eq!(measure.bounds(label).unwrap(), bounds);
    }
}
