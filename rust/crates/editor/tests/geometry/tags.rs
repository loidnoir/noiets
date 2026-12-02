use std::{cell::RefCell, rc::Rc};

use editor::{EditorEvent, LinkKind};
use gpui::{EntityInputHandler, Modifiers, TestAppContext, TextRun, point, px, underline_y_offset};

use super::helpers::open;

pub(super) fn tag_badges_shrink_and_center_without_moving_the_row(cx: &mut TestAppContext) {
    let source = "intro\n__LEFT REF RIGHT__\n__LEFT #TAG RIGHT__";
    let (view, cx) = open(cx, source, 500., 250.);
    let events = Rc::new(RefCell::new(Vec::new()));
    let _subscription = cx.update(|_, cx| {
        let events = Rc::clone(&events);
        cx.subscribe(&view, move |_, event: &EditorEvent, _| {
            events.borrow_mut().push(event.clone())
        })
    });
    let mut click = None;
    for delta in [-2., 0., -4.] {
        if delta != -2. {
            view.update_in(cx, |editor, _, cx| {
                let mut theme = editor.theme().clone();
                theme.tag_chip.text_size_delta = px(delta);
                editor.set_theme(theme, cx);
            });
            cx.run_until_parked();
        }
        click = Some(view.update_in(cx, |editor, window, cx| {
            let bounds = window.bounds();
            let scale = window.scale_factor();
            let role = editor.theme().fonts.body.clone();
            let size = role.size + px(delta);
            let tag_start = source.find("#TAG").unwrap();
            let base = window.text_system().shape_line(
                "#TAG".into(),
                role.size,
                &[TextRun {
                    len: 4,
                    font: role.font.clone(),
                    ..Default::default()
                }],
                None,
            );
            let small = window.text_system().shape_line(
                "#TAG".into(),
                size,
                &[TextRun {
                    len: 4,
                    font: role.font.clone(),
                    ..Default::default()
                }],
                None,
            );
            let tag = editor
                .bounds_for_range(tag_start..tag_start + 4, bounds, window, cx)
                .unwrap();
            let reference_start = source.find("LEFT").unwrap();
            let reference = editor
                .bounds_for_range(reference_start..reference_start + 4, bounds, window, cx)
                .unwrap();
            assert!(
                (tag.size.width - small.width).abs() < px(0.01),
                "delta={delta}"
            );
            assert_eq!(tag.size.height, reference.size.height);
            let quads = window.painted_quads();
            let chip = quads
                .iter()
                .find(|quad| quad.background == editor.palette().primary.opacity(0.14).into())
                .unwrap();
            let height = reference.size.height
                - editor.theme().line_spacing
                - editor.theme().tag_chip.geometry.height_inset;
            assert!((chip.bounds.size.height.0 / scale - height.as_f32()).abs() <= 0.5);
            assert!(
                (chip.bounds.left().0 / scale
                    - (tag.left() - editor.theme().tag_chip.geometry.horizontal_padding).as_f32())
                .abs()
                    <= 0.5
            );
            let strokes = window.painted_underlines();
            let stroke_at = |row: gpui::Bounds<gpui::Pixels>, x: gpui::Pixels| {
                strokes
                    .iter()
                    .find(|stroke| {
                        (stroke.bounds.left().0 / scale - x.as_f32()).abs() <= 0.5
                            && stroke.bounds.top().0 / scale >= row.top().as_f32()
                            && stroke.bounds.bottom().0 / scale <= row.bottom().as_f32() + 0.5
                    })
                    .unwrap()
                    .bounds
                    .top()
                    .0
                    / scale
            };
            let before = stroke_at(reference, reference.left()) - reference.top().as_f32();
            let after = stroke_at(tag, reference.left()) - tag.top().as_f32();
            assert!((before - after).abs() <= 0.5);
            if delta < 0. {
                assert!(tag.size.width < base.width);
                let font_id = small.runs[0].font_id;
                let cap = window.text_system().cap_height(font_id, size);
                let baseline_from_underline =
                    underline_y_offset(tag.size.height, small.ascent, small.descent)
                        - (tag.size.height + small.ascent - small.descent) / 2.;
                let cap_center =
                    stroke_at(tag, tag.left()) - (baseline_from_underline + cap / 2.).as_f32();
                assert!(
                    (cap_center - chip.bounds.center().y.0 / scale).abs() <= 0.5,
                    "delta={delta}"
                );
            }
            let inside = editor
                .bounds_for_range(tag_start + 1..tag_start + 1, bounds, window, cx)
                .unwrap();
            assert_eq!(
                editor.character_index_for_point(
                    point(inside.left() + px(1.), tag.center().y),
                    window,
                    cx
                ),
                Some(tag_start + 1)
            );
            tag.center()
        }));
    }
    cx.simulate_click(click.unwrap(), Modifiers::none());
    assert_eq!(
        *events.borrow(),
        [EditorEvent::OpenLink {
            kind: LinkKind::Tag,
            target: "TAG".into()
        }]
    );
}
