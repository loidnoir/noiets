use std::{env, fs, path::PathBuf, time::Duration};

use gpui::{
    AppContext, EntityInputHandler, Focusable, HeadlessAppContext, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PlatformInput, Result, point, px, size,
};
use noiets_core::Vault;
use noiets_editor::{Editor, theme};
use tempfile::tempdir;

pub(super) fn run(app: &mut HeadlessAppContext) -> Result<()> {
    let source = "Inventory\n\n- Load the ferry before the crossing. Account for every crate and passenger on the manifest.\n    1. Count the crates\n          + [x] Check the lamps\n    2. Weigh the cargo\n\n- Unrelated item\n* Star item\n+ Plus item\n- [ ] Open item\n";
    let root = tempdir()?;
    let path = root.path().join("Inventory.md");
    fs::write(&path, source)?;
    let vault = Vault::open_file(&path)?;
    let handle = app.open_window(size(px(420.), px(510.)), |window, cx| {
        let editor = cx.new(|cx| Editor::new(vault, cx));
        window.focus(&editor.focus_handle(cx), cx);
        editor
    })?;
    app.update_window(handle.into(), |_, window, _| window.activate_window())?;
    let draw = |app: &mut HeadlessAppContext, ms| {
        app.advance_clock(Duration::from_millis(ms));
        app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))
    };
    let select = |app: &mut HeadlessAppContext, offset| {
        handle.update(app, |editor, window, cx| {
            editor.set_selected_text_range(offset..offset, window, cx)
        })
    };
    let rect = |app: &mut HeadlessAppContext, s: &str| {
        handle.update(app, |editor, window, cx| {
            let i = source.find(s).unwrap();
            editor
                .bounds_for_range(i..i, window.bounds(), window, cx)
                .unwrap()
        })
    };
    app.run_until_parked();
    draw(app, 0)?;
    let scale = handle.update(app, |_, w, _| w.scale_factor())?;
    let pixel = |v: gpui::Pixels| (f32::from(v) * scale).round() as u32;
    let root_marker = rect(app, "Inventory")?;
    assert_eq!(root_marker.left(), rect(app, "- Load")?.left());
    let tail = rect(app, "manifest.")?;
    let child = rect(app, "1. Count")?;
    let child_label = rect(app, "Count the")?;
    let grandchild = rect(app, "+ [x]")?;
    let sibling = rect(app, "2. Weigh")?;
    let blank = rect(app, "\n- Unrelated")?;
    assert!(root_marker.top() < tail.top());
    let measure = |app: &mut HeadlessAppContext| -> Result<[u32; 5]> {
        let image = app.capture_screenshot(handle.into())?;
        let bg = image[(0, 0)].0[0];
        let gutter = |y, right| {
            (pixel(root_marker.left())..pixel(right))
                .map(|x| u32::from(image[(x, pixel(y))].0[0].abs_diff(bg)))
                .sum()
        };
        Ok([
            gutter(tail.bottom() - px(1.), child.left()),
            gutter(child.bottom() - px(1.), child_label.left()),
            gutter(grandchild.top() + px(2.), grandchild.left()),
            gutter(sibling.top() + px(2.), grandchild.left()),
            gutter(blank.center().y, grandchild.left()),
        ])
    };
    for (name, palette) in [("light", theme::KODA_GLADE), ("dark", theme::KODA_MOSS)] {
        app.update(|cx| cx.set_global(palette));
        draw(app, 250)?;
        let image = app.capture_screenshot(handle.into())?;
        let bg = image[(0, 0)].0[0];
        let reference = rect(app, "Open item")?;
        assert_eq!(reference.left(), root_marker.left() + px(20.));
        let mut boxes = Vec::new();
        for label in ["Unrelated item", "Star item", "Plus item", "Open item"] {
            let row = rect(app, label)?;
            let indent = if label == "Open item" { 20. } else { 16. };
            assert_eq!(row.left(), root_marker.left() + px(indent), "{label}");
            let mut bounds = [u32::MAX, u32::MAX, 0, 0];
            let top = pixel(row.top());
            for y in top..pixel(row.bottom()) {
                for x in pixel(root_marker.left())..pixel(row.left()) {
                    if image[(x, y)].0[0].abs_diff(bg) > 20 {
                        bounds = [
                            bounds[0].min(x),
                            bounds[1].min(y - top),
                            bounds[2].max(x),
                            bounds[3].max(y - top),
                        ];
                    }
                }
            }
            assert!(bounds[0] < bounds[2] && bounds[1] < bounds[3]);
            let middle = (
                (bounds[0] + bounds[2]) / 2,
                top + (bounds[1] + bounds[3]) / 2,
            );
            assert_eq!(
                image[middle].0[0].abs_diff(bg) > 20,
                label != "Open item",
                "{label}: ordinary bullets should be filled, open tasks hollow"
            );
            assert!(
                bounds[0].abs_diff(pixel(root_marker.left())) <= 1,
                "{label}: marker must start at the prose margin, got {bounds:?}"
            );
            boxes.push(bounds);
        }
        let open = boxes[3];
        for bullet in &boxes[..3] {
            for axis in [0, 1] {
                let diameter = |b: &[u32; 4]| (b[axis + 2] - b[axis] + 1) as f32;
                let center = |b: &[u32; 4]| (b[axis + 2] + b[axis]) as f32 / 2.;
                assert!(
                    (diameter(bullet) - diameter(&open) * 2. / 3.).abs() <= 1.,
                    "filled bullets should be two-thirds the open task diameter: {boxes:?}"
                );
                if axis == 1 {
                    assert!((center(bullet) - center(&open)).abs() <= 1., "{boxes:?}");
                }
            }
        }
        let full = measure(app)?;
        assert!(full[0] > 0, "the number is indented from the flush bullet");
        assert!(
            full[1] > 0 && full[2] > 0,
            "missing elbow from the number to its nested task: {full:?}"
        );
        assert_eq!(
            full[3], 0,
            "the rail must not continue to the next same-level number"
        );
        assert_eq!(full[4], 0, "the guide crosses a blank line");
        let label = rect(app, "Check the lamps")?;
        let row = pixel(grandchild.top())..pixel(grandchild.bottom());
        let split = pixel(grandchild.left() - px(1.));
        let end = pixel(label.left() - px(3.));
        let occupied = |x| row.clone().any(|y| image[(x, y)].0[0].abs_diff(bg) > 12);
        let check = (split..end).rev().find(|&x| occupied(x)).unwrap();
        let check_left = (split..=check)
            .rev()
            .take_while(|&x| occupied(x))
            .last()
            .unwrap();
        let elbow_right = (pixel(child.left())..check_left)
            .rev()
            .find(|&x| occupied(x))
            .unwrap();
        assert!(
            check_left - elbow_right >= pixel(px(5.)),
            "not enough space between the elbow and ✓: {elbow_right}..{check_left}"
        );
        if let Some(path) = env::var_os("NOIETS_CAPTURE_DIR").map(PathBuf::from) {
            fs::create_dir_all(&path)?;
            app.capture_screenshot(handle.into())?
                .save(path.join(format!("list-guides-{name}.png")))?;
        }
        let preview = rect(app, "Load the")?;
        assert_eq!(preview.left(), root_marker.left() + px(16.));
        handle.update(app, |editor, window, cx| {
            let mut hit =
                |x| editor.character_index_for_point(gpui::point(x, tail.center().y), window, cx);
            assert_eq!(hit(preview.left() - px(0.25)), hit(root_marker.left()));
        })?;
        select(app, source.find(" Load the").unwrap())?;
        draw(app, 0)?;
        assert_eq!(rect(app, "Load the")?, preview);
        draw(app, 75)?;
        let middle = rect(app, "Load the")?;
        assert_eq!(
            rect(app, "manifest.")?.left() - tail.left(),
            middle.left() - preview.left()
        );
        draw(app, 250)?;
        let editing = rect(app, "Load the")?;
        assert!(editing.left() < middle.left() && middle.left() < preview.left());
        let separator = " Load the";
        let separator_offset = source.find(separator).unwrap();
        let gap_left = rect(app, separator)?.left();
        let gap = editing.left() - gap_left;
        let space = rect(app, "the ferry")?.left() - rect(app, " the ferry")?.left();
        assert!((gap - space).abs() < px(0.5), "{gap:?} vs {space:?}");
        assert_eq!(editing.top(), preview.top());
        assert_eq!(rect(app, "manifest.")?.top(), tail.top());
        select(app, 0)?;
        draw(app, 0)?;
        draw(app, 250)?;
        assert_eq!(rect(app, "Load the")?, preview);
        let raw_midpoint = (gap_left + editing.left()) / 2.;
        let preview_midpoint = (gap_left + preview.left()) / 2.;
        let press = point((raw_midpoint + preview_midpoint) / 2., preview.center().y);
        let dispatch = |app: &mut HeadlessAppContext, event| {
            app.update_window(handle.into(), |_, window, cx| {
                window.dispatch_event(event, cx)
            })
        };
        let selection = |app: &mut HeadlessAppContext| {
            handle.update(app, |editor, window, cx| {
                editor.selected_text_range(false, window, cx).unwrap().range
            })
        };
        dispatch(
            app,
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: press,
                click_count: 1,
                ..Default::default()
            }),
        )?;
        assert_eq!(selection(app)?, separator_offset..separator_offset);
        draw(app, 0)?;
        draw(app, 250)?;
        assert_eq!(rect(app, "Load the")?, editing);
        let drag = |position| {
            PlatformInput::MouseMove(MouseMoveEvent {
                position,
                pressed_button: Some(MouseButton::Left),
                modifiers: Default::default(),
            })
        };
        dispatch(app, drag(press + point(px(0.25), px(0.))))?;
        assert_eq!(
            selection(app)?,
            separator_offset..separator_offset,
            "a tiny move as the preview gap shrinks must not select the separator"
        );
        let target = point(rect(app, "the ferry")?.left(), press.y);
        dispatch(app, drag(target))?;
        dispatch(
            app,
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position: target,
                click_count: 1,
                ..Default::default()
            }),
        )?;
        assert_eq!(
            selection(app)?,
            separator_offset..source.find("the ferry").unwrap()
        );
        select(app, source.find("Open item").unwrap())?;
        draw(app, 0)?;
        draw(app, 75)?;
        assert!(rect(app, "Open item")?.left() > reference.left());
        select(app, 0)?;
        draw(app, 0)?;
        draw(app, 250)?;
        select(app, source.find("Count the").unwrap())?;
        draw(app, 0)?;
        assert_eq!(
            measure(app)?,
            full,
            "entering the line should start at its current opacity"
        );
        draw(app, 75)?;
        let mid = measure(app)?;
        assert!(
            mid[1] > 0 && mid[1] < full[1],
            "the edited line should fade, not snap: {full:?} -> {mid:?}"
        );
        draw(app, 250)?;
        let mut edited = full;
        edited[1] = 0;
        assert_eq!(
            measure(app)?,
            edited,
            "only the edited physical line should lose its guide"
        );
        assert_eq!(rect(app, "1. Count")?, child);
        select(app, 0)?;
        draw(app, 0)?;
        draw(app, 75)?;
        assert!((1..full[1]).contains(&measure(app)?[1]));
        draw(app, 250)?;
        assert_eq!(measure(app)?, full);
    }
    app.update(|cx| cx.set_global(theme::KODA_GLADE));
    assert!(!handle.update(app, |editor, _, _| editor.is_dirty())?);
    assert_eq!(fs::read(&path)?, source.as_bytes());
    Ok(())
}
