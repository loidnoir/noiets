use super::helpers::{TestImage, head, open};
use editor::{Editor, EditorEvent, EditorTheme, ImageSource};
use gpui::{
    EntityInputHandler, Focusable, Modifiers, MouseButton, MouseDownEvent, ScrollDelta,
    ScrollEvent, TestAppContext, VisualTestContext, point, px, size,
};
use std::{cell::RefCell, rc::Rc, sync::Arc};

pub(super) fn image_open_and_viewport_demand(cx: &mut TestAppContext) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let image = TestImage::bmp("offscreen", 30, 30);
    let offscreen = Arc::new(AtomicUsize::new(0));
    let text = format!(
        "intro\n![[diagram.svg]]\n{}![[offscreen.bmp]]",
        "line\n".repeat(100)
    );
    let (view, cx) = open(cx, &text, 560., 180.);
    let events = Rc::new(RefCell::new(Vec::new()));
    let _sub = cx.update(|_, cx| {
        let events = events.clone();
        cx.subscribe(&view, move |_, event: &EditorEvent, _| {
            events.borrow_mut().push(event.clone())
        })
    });
    view.update_in(cx, |editor, _, cx| {
        let count = offscreen.clone();
        let path = image.0.clone();
        editor.set_image_resolver(
            Some(Arc::new(move |reference| {
                if reference == "offscreen.bmp" {
                    count.fetch_add(1, Ordering::Relaxed);
                }
                Some(ImageSource::Local(path.clone()))
            })),
            cx,
        );
    });
    cx.run_until_parked();
    assert_eq!(offscreen.load(Ordering::Relaxed), 0);
    let position = view.update_in(cx, |editor, window, cx| {
        let bounds = window.bounds();
        let source = editor.bounds_for_range(6..6, bounds, window, cx).unwrap();
        assert_eq!(
            source.size.height,
            editor
                .bounds_for_range(0..0, bounds, window, cx)
                .unwrap()
                .size
                .height
        );
        source.origin + point(px(2.), px(4.))
    });
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position,
        click_count: 2,
        modifiers: Modifiers {
            shift: true,
            ..Default::default()
        },
        ..Default::default()
    });
    cx.run_until_parked();
    assert_eq!(
        *events.borrow(),
        [EditorEvent::OpenImage {
            reference: "diagram.svg".into(),
            source: ImageSource::Local(image.0.clone())
        }]
    );
    cx.simulate_keystrokes("cmd-down");
    cx.run_until_parked();
    assert_eq!(offscreen.load(Ordering::Relaxed), 1);
}

pub(super) fn local_images_replace_source_and_emit_events(cx: &mut TestAppContext) {
    let small = TestImage::bmp("small", 35, 20);
    let large = TestImage::bmp("large", 1120, 1000);
    let text = "intro\n![[small.bmp]]\n![large](large.bmp)\n![[broken.bmp]]\n![[unresolved.png]]\n![](https://test/image.png)\nend";
    let (view, cx) = cx.add_window_view(|_, cx| Editor::new(text, EditorTheme::standard(cx), cx));
    cx.simulate_resize(size(px(900.), px(720.)));
    let events = Rc::new(RefCell::new(Vec::new()));
    let _sub = cx.update(|_, cx| {
        let events = events.clone();
        cx.subscribe(&view, move |_, event: &EditorEvent, _| {
            events.borrow_mut().push(event.clone())
        })
    });
    let first = text.find("![[small").unwrap();
    let second = text.find("![large").unwrap();
    let bad = text.find("![[broken").unwrap();
    let remote = text.find("![](").unwrap();
    cx.run_until_parked();
    view.update_in(cx, |editor, window, cx| {
        window.focus(&editor.focus_handle(cx), cx);
        assert!(
            editor
                .bounds_for_range(first..first + 1, window.bounds(), window, cx)
                .unwrap()
                .size
                .width
                > px(1.5)
        );
        let small = small.0.clone();
        let large = large.0.clone();
        editor.set_image_resolver(
            Some(Arc::new(move |reference| match reference {
                "small.bmp" => Some(ImageSource::Local(small.clone())),
                "large.bmp" => Some(ImageSource::Local(large.clone())),
                "broken.bmp" => Some(ImageSource::Local(small.join("missing"))),
                r if r.starts_with("https://") => Some(ImageSource::Remote(r.into())),
                _ => None,
            })),
            cx,
        );
    });
    cx.run_until_parked();
    let (point_in_image, point_after_image) = view.update_in(cx, |editor, window, cx| {
        let bounds = window.bounds();
        let mut at = |index| {
            editor
                .bounds_for_range(index..index, bounds, window, cx)
                .unwrap()
        };
        let intro = at(0);
        let small = at(first);
        let big = at(second);
        assert_eq!(small.left(), intro.left());
        assert_eq!(small.size.height, px(36.));
        assert!((big.size.height - px(436.)).abs() < px(0.01));
        assert_eq!(big.top(), small.bottom());
        assert_eq!(at(bad).size.height, intro.size.height);
        assert_eq!(at(remote).size.height, intro.size.height);
        (
            point(small.left() + px(34.), small.top() + px(10.)),
            point(small.left() + px(38.), small.top() + px(10.)),
        )
    });
    cx.simulate_click(point_in_image, Modifiers::none());
    assert_eq!(head(&view, cx), 0);
    assert_eq!(
        *events.borrow(),
        [EditorEvent::OpenImage {
            reference: "small.bmp".into(),
            source: ImageSource::Local(small.0.clone())
        }]
    );
    cx.simulate_click(point_after_image, Modifiers::none());
    assert!((first..second).contains(&head(&view, cx)));
    let raw = view.update_in(cx, |editor, window, cx| {
        editor
            .bounds_for_range(first..first, window.bounds(), window, cx)
            .unwrap()
    });
    assert_ne!(raw.size.height, px(36.));
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: raw.origin + point(px(2.), px(5.)),
        click_count: 2,
        ..Default::default()
    });
    cx.simulate_mouse_up(raw.origin, MouseButton::Left, Modifiers::none());
    assert_eq!(events.borrow().len(), 2);
    cx.simulate_keystrokes("cmd-up down");
    assert!((first..second).contains(&head(&view, cx)));
}

pub(super) fn loading_an_image_preserves_the_scrolled_block(cx: &mut TestAppContext) {
    let image = TestImage::bmp("scroll", 200, 200);
    let text = format!(
        "start\n![[scroll.bmp]]\n{}anchor\n{}",
        "line\n".repeat(10),
        "line\n".repeat(20)
    );
    let (view, cx) = cx.add_window_view(|_, cx| Editor::new(&text, EditorTheme::standard(cx), cx));
    cx.simulate_resize(size(px(700.), px(200.)));
    cx.run_until_parked();
    let at = text.find("anchor").unwrap();
    let y = |cx: &mut VisualTestContext| {
        view.update_in(cx, |editor, window, cx| {
            editor
                .bounds_for_range(at..at, window.bounds(), window, cx)
                .unwrap()
                .top()
        })
    };
    cx.simulate_event(ScrollEvent {
        position: point(px(100.), px(70.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-240.))),
        ..Default::default()
    });
    let before = y(cx);
    assert!(before > px(28.) && before < px(160.));
    view.update_in(cx, |editor, _, cx| {
        let path = image.0.clone();
        editor.set_image_resolver(
            Some(Arc::new(move |_| Some(ImageSource::Local(path.clone())))),
            cx,
        );
    });
    cx.run_until_parked();
    assert_eq!(before, y(cx));
}

pub(super) fn negative_replacement_settings_keep_block_tops_sorted(cx: &mut TestAppContext) {
    let image = TestImage::bmp("negative-margin", 20, 20);
    let text = "intro\n---\n\n| H | Value |\n|---|---|\n| B | Value |\n\n![[image.bmp]]\nend";
    let (view, cx) = open(cx, text, 600., 360.);
    view.update_in(cx, |editor, _, cx| {
        let mut theme = editor.theme().clone();
        theme.rule.row_height = px(-8.);
        theme.table.row_height = px(-32.);
        theme.table.delimiter_height = px(-4.);
        theme.image.vertical_margin = px(-16.);
        editor.set_theme(theme, cx);
        let path = image.0.clone();
        editor.set_image_resolver(
            Some(Arc::new(move |_| Some(ImageSource::Local(path.clone())))),
            cx,
        );
    });
    cx.run_until_parked();
    view.update_in(cx, |editor, window, cx| {
        let bounds = window.bounds();
        let mut rows = text.split('\n').scan(0, |start, line| {
            let at = *start;
            *start += line.len() + 1;
            Some(editor.bounds_for_range(at..at, bounds, window, cx).unwrap())
        });
        let first = rows.next().unwrap();
        let mut previous = first;
        for (index, row) in rows.enumerate() {
            assert!(row.top() >= previous.top(), "line {}", index + 1);
            match index + 1 {
                1 | 3..=5 => assert_eq!(row.top(), previous.top()),
                2 | 6 | 8 => assert_eq!(row.top(), previous.bottom()),
                7 => assert_eq!(row.size.height, px(20.)),
                _ => {}
            }
            previous = row;
        }
    });
}
