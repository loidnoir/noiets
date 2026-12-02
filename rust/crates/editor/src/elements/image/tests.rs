use super::*;
use crate::{Editor, EditorTheme, PreviewOptions, document::Document, layout::Hit};
use gpui::{EntityInputHandler, ScrollDelta, ScrollEvent, TestAppContext, point, px, size};
use std::{
    fs,
    sync::atomic::{AtomicBool, Ordering},
};

struct Bmp(PathBuf);

impl Bmp {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "noiets-image-cache-{}-{name}.bmp",
            std::process::id()
        ));
        let mut data = b"BM".to_vec();
        for n in [58_u32, 0, 54, 40, 1, 1] {
            data.extend(n.to_le_bytes());
        }
        data.extend([1, 0, 24, 0]);
        data.resize(58, 0);
        fs::write(&path, data).unwrap();
        Self(path)
    }
}

impl Drop for Bmp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[gpui::test]
fn viewport_cache_shares_resources_evicts_and_retries(cx: &mut TestAppContext) {
    let shared = Bmp::new("shared");
    let far = Bmp::new("far");
    let recovered = Bmp::new("recovered");
    let exists = Arc::new(AtomicBool::new(false));
    let text = format!(
        "intro\r\n![[one.bmp]]\r\n![[alias.bmp]]\r\n![[missing.bmp]]\r\n\r\n| a |\r\n|---|\r\n\r\n---\r\n\r\n{}![[far.bmp]]\r\nafter",
        "line\r\n".repeat(240)
    );
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut editor = Editor::new(&text, EditorTheme::standard(cx), cx);
        editor.images.cache.byte_budget = Some(8);
        let (shared, far, recovered, exists) = (
            shared.0.clone(),
            far.0.clone(),
            recovered.0.clone(),
            exists.clone(),
        );
        editor.set_image_resolver(
            Some(Arc::new(move |reference| match reference {
                "one.bmp" | "alias.bmp" => Some(ImageSource::Local(shared.clone())),
                "far.bmp" => Some(ImageSource::Local(far.clone())),
                "missing.bmp" if exists.load(Ordering::Relaxed) => {
                    Some(ImageSource::Local(recovered.clone()))
                }
                _ => None,
            })),
            cx,
        );
        editor.set_preview_options(
            PreviewOptions {
                always_preview: true,
                ..Default::default()
            },
            cx,
        );
        editor
    });
    cx.simulate_resize(size(px(700.), px(320.)));
    cx.run_until_parked();
    let original = view.read_with(cx, |editor, _| {
        let image = editor.images.ready("one.bmp").unwrap();
        assert!(Arc::ptr_eq(
            image,
            editor.images.ready("alias.bmp").unwrap()
        ));
        assert_eq!(editor.images.cache.len(), 1);
        assert!(editor.images.source("missing.bmp").is_none());
        for line in [1, 6, 8] {
            let buffer = editor.core.buffer();
            let offset = buffer.line_range(line).start;
            let hit = editor.layout.row_edge(
                buffer,
                Hit {
                    offset,
                    affinity: Default::default(),
                },
                true,
            );
            assert_eq!(hit.offset, buffer.line_range(line).end - 1);
        }
        image.id
    });
    let scroll = |cx: &mut gpui::VisualTestContext, delta| {
        cx.simulate_event(ScrollEvent {
            position: point(px(100.), px(70.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
            ..Default::default()
        })
    };
    scroll(cx, -10_000.);
    cx.run_until_parked();
    let far_id = view.read_with(cx, |editor, _| editor.images.ready("far.bmp").unwrap().id);
    exists.store(true, Ordering::Relaxed);
    scroll(cx, 10_000.);
    cx.run_until_parked();
    view.update_in(cx, |editor, _, cx| {
        assert!(editor.images.ready("missing.bmp").is_some());
        assert!(editor.images.ready("far.bmp").is_none());
        assert_eq!(editor.images.ready("one.bmp").unwrap().id, original);
        editor.image_paint_failed(original, cx);
    });
    cx.run_until_parked();
    view.read_with(cx, |editor, _| {
        assert!(editor.layout.block(1).text.is_some());
        assert!(editor.layout.block(2).text.is_some());
    });
    scroll(cx, -10_000.);
    cx.run_until_parked();
    view.update_in(cx, |editor, window, cx| {
        assert_ne!(editor.images.ready("far.bmp").unwrap().id, far_id);
        editor.replace_text_in_range(Some(0..text.len()), "short", window, cx);
    });
    cx.run_until_parked();
    assert!(
        view.read_with(cx, |editor, _| editor.images.references.is_empty()
            && editor.images.cache.is_empty())
    );
}

#[test]
fn image_reference_matches_swift_line_detection() {
    for (line, expected) in [
        (" ![[ file.PNG ]] ", Some("file.PNG")),
        ("![[a.jpeg]]", Some("a.jpeg")),
        ("![[a.gif]]", Some("a.gif")),
        ("![[a.HEIC]]", Some("a.HEIC")),
        ("![[a.webp]]", Some("a.webp")),
        ("![[a.tiff]]", Some("a.tiff")),
        ("![[a.bmp]]", Some("a.bmp")),
        ("![[a.jpg]]", Some("a.jpg")),
        ("![[note]]", None),
        ("![[a.tif]]", None),
        ("![[a.png|caption]]", None),
        ("![[a.png]] trailing", None),
        ("# ![[a.png]]", None),
        (" ![猫](folder/a(b).png) ", Some("folder/a(b).png")),
        ("![](https://host/file)", Some("https://host/file")),
        ("![alt](picture) trailing", None),
        ("![alt](picture) trailing )", None),
        ("! ignored ![alt](picture)", None),
        ("![**alt**](picture)", None),
        ("![alt]()", None),
        ("![a](x) ![b](y)", None),
    ] {
        assert_eq!(image_reference(line), expected, "{line:?}");
    }
    let doc = Document::new("> ![[a.png]]\n- ![[a.png]]\n# ![[a.png]]\n![[real.png]]".into());
    assert_eq!(doc.image(0), None);
    assert_eq!(doc.image(1), None);
    assert_eq!(doc.image(2), None);
    assert_eq!(doc.image(3), Some("real.png"));
}
