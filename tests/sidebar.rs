#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() -> gpui::Result<()> {
    use gpui::{
        AppContext, HeadlessAppContext, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
        PlatformInput, TestApp, point, px, size,
    };
    use noiets::WritingWindow;
    use noiets_core::Vault;
    use noiets_editor::theme;
    use noiets_store::{LayoutStore, SavedLayout};
    use std::{fs, path::Path};
    const DARK_LIST_BG: u32 = 0x1e1f21;
    sidebar_resize()?;
    let root = tempfile::tempdir()?;
    let cache = tempfile::tempdir()?;
    let dir = root.path().join("Scratchpad");
    fs::create_dir_all(dir.join("Notes/Meetings"))?;
    fs::create_dir(dir.join("Art"))?;
    fs::create_dir(dir.join("Zines"))?;
    fs::write(
        dir.join("Notes/Log.md"),
        "---\nname: The last ferry\ntags: [harbor, field-notes, voyage]\n---\n# The last ferry\n\nAt 18:40 the ticket clerk turned the sign to **Closed**. A boy on the pier kept waving.\n\n- [x] Buy two tickets\n- [ ] Pack the sound kit\n  - [ ] Spare batteries\n  - [ ] Wind cover",
    )?;
    fs::write(
        dir.join("Notes/Day.md"),
        "---\nname: A very long title about recording the crossing at sunset on a windy night\ntags: [tide, research]\n---\nCheck the levels again on the pier before boarding.",
    )?;
    fs::write(dir.join("Notes/Meetings/Friday.md"), "Friday")?;
    fs::write(
        dir.join("Notes/Title.md"),
        "---\nname: 'Lumière'\ndescription: '   '\ntags: [\"one\\ntwo\"]\n---\n東京 🌅 café e\u{301} 雨 — morning light before the first bridge.",
    )?;
    fs::write(
        dir.join("Notes/Empty.md"),
        "---\ntags: []\ndate: 17.09.2026\ndescription: |\n  東京 🌅 café e\u{301} 雨 —\n  morning light before the first bridge.\n---\nDifferent body.",
    )?;
    let five_hours_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(5 * 3600);
    for (age, note) in ["Title", "Empty", "Day", "Log"].iter().enumerate() {
        fs::File::open(dir.join(format!("Notes/{note}.md")))?
            .set_modified(five_hours_ago - std::time::Duration::from_secs(age as u64))?;
    }
    let layouts = LayoutStore::new(root.path());
    layouts.save(&[SavedLayout {
        name: "Field notes".into(),
        query: "tag:harbor".into(),
    }])?;
    let mut app = HeadlessAppContext::with_platform(
        gpui_platform::current_platform(true).text_system(),
        std::sync::Arc::new(()),
        gpui_platform::current_headless_renderer,
    );
    app.update(|cx| {
        noiets::bind_keys(cx);
        theme::register_fonts(cx)
    })?;
    for width in [1120., 800., 640., 360., 400.] {
        let narrow = width <= 400.;
        let mut vault = Vault::with_cache(&dir, cache.path())?;
        vault.open_note("Notes/Log.md")?;
        let shell = app.open_window(size(px(width), px(550.)), |w, cx| {
            cx.new(|cx| {
                WritingWindow::with_layouts(
                    vault,
                    "Log".into(),
                    |_| Ok(LayoutStore::new(root.path())),
                    w,
                    cx,
                )
            })
        })?;
        app.update_window(shell.into(), |_, w, _| w.activate_window())?;
        app.run_until_parked();
        for (name, colors) in [("light", theme::KODA_GLADE), ("dark", theme::KODA_MOSS)] {
            app.update_window(shell.into(), |_, w, cx| {
                cx.set_global(colors);
                w.refresh();
                w.draw(cx).clear(cx);
            })?;
            let image = app.capture_screenshot(shell.into())?;
            if let Some(output) = std::env::var_os("NOIETS_CAPTURE_DIR") {
                let output = std::path::PathBuf::from(output);
                fs::create_dir_all(&output)?;
                image.save(output.join(format!("sidebar-{width}-{name}.png")))?;
            }
            let scale = image.width() / width as u32;
            let left = image.width() * 12 / 100 + 2 * scale;
            let right = image.width() * 32 / 100 - 2 * scale;
            let mut date_ink = (left..right).filter(|&x| {
                (224 * scale..239 * scale)
                    .any(|y| (0..3).any(|c| image[(x, y)][c].abs_diff(image[(left, y)][c]) > 32))
            });
            let date_span = date_ink
                .next()
                .map_or(0, |first| date_ink.next_back().unwrap_or(first) - first + 1);
            assert!(
                date_span >= 60 * scale,
                "clipped 17.09.2026 at {width}px ({name}): {}px of ink",
                date_span as f32 / scale as f32
            );
            let pixel = |x: u32, y: u32| image[(x * scale, y * scale)].0;
            let origin = width as u32 * 12 / 100;
            let list_bg = if colors == theme::KODA_MOSS {
                let sidebar = pixel(3, 480);
                assert_eq!(sidebar, [0x23, 0x24, 0x27, 255], "tree at {width}px");
                assert_eq!(pixel(width as u32 - 5, 480), sidebar, "editor at {width}px");
                DARK_LIST_BG
            } else {
                colors.bg
            };
            assert_eq!(
                pixel(origin + 3, 480),
                u32::from(gpui::rgb(list_bg)).to_be_bytes(),
                "note list at {width}px"
            );
            let heading = (colors.heading << 8).to_be_bytes();
            let mut age_ink = (left..right).filter(|&x| {
                (132 * scale..141 * scale)
                    .any(|y| (0..3).all(|c| image[(x, y)][c].abs_diff(heading[c]) <= 6))
            });
            let age_span = age_ink.next().map_or(0, |first| {
                (age_ink.next_back().unwrap_or(first) - first + 1) / scale
            });
            assert!(
                (if narrow { 10..=17 } else { 60..=70 }).contains(&age_span),
                "expected {} at {width}px ({name}), got {age_span}px of time ink",
                if narrow { "5h" } else { "5 hours ago" }
            );
            let badge_x = origin
                + if narrow {
                    41
                } else if width == 640. {
                    100
                } else {
                    113
                };
            let distance =
                |a: [u8; 4], b: [u8; 4]| (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap();
            let badge_bg = pixel(origin + 2, 129);
            let fill = pixel(badge_x, 129);
            let border = pixel(badge_x, 128);
            assert!(
                distance(fill, badge_bg) >= 10
                    && distance(border, badge_bg) > distance(fill, badge_bg) + 20,
                "{} needs a tinted fill and a stronger border at {width}px ({name})",
                if width >= 800. {
                    "tag badge"
                } else {
                    "+1 badge"
                }
            );
            assert!(
                (badge_x - 7..badge_x + 7)
                    .any(|x| (132..140).any(|y| distance(pixel(x, y), fill) > 55)),
                "missing badge label at {width}px ({name})"
            );
            if matches!(width as u32, 800 | 1120) {
                let marker = (colors.marker << 8).to_be_bytes();
                let is_marker = |x, y| pixel(origin + x, y)[..3] == marker[..3];
                assert!(
                    is_marker(90, 416)
                        && is_marker(110, 416)
                        && pixel(origin + 94, 418) == pixel(origin + 2, 418)
                        && is_marker(97, 418),
                    "1 of 4 must leave the first quarter hollow and fill the remaining three quarters at {width}px ({name})"
                );
                let count_color = (colors.text << 8).to_be_bytes();
                let end = (origin + 161).min(width as u32 * 32 / 100 - 14);
                let mut count_ink = (origin + 122..end)
                    .filter(|&x| (413..424).any(|y| distance(pixel(x, y), count_color) <= 20));
                let count_span = count_ink.next().map_or(0, |first| {
                    count_ink.next_back().unwrap_or(first) - first + 1
                });
                let (label, expected) = if width == 1120. {
                    ("1 of 4", 27..=35)
                } else {
                    ("1/4", 13..=22)
                };
                assert!(
                    expected.contains(&count_span),
                    "expected {label} at {width}px ({name}), got {count_span}px of count ink"
                );
            }
            if width == 800. {
                let y = 334 * scale;
                let bg = image[(left, y)];
                let has_ink = |x| image[(x, y)] != bg;
                let edges = ((origin + 82) * scale..right)
                    .filter(|&x| has_ink(x - 1) != has_ink(x))
                    .collect::<Vec<_>>();
                let &[tag_left, tag_right, overflow_left, overflow_right] = edges.as_slice() else {
                    panic!(
                        "expected a tag followed by +1 at {width}px ({name}), got edges {edges:?}"
                    );
                };
                let muted = gpui::rgb(colors.muted);
                let fill = u32::from(gpui::rgb(list_bg).blend(muted.opacity(0.15))).to_be_bytes();
                let muted_text = u32::from(muted).to_be_bytes();
                let has_overflow_label = (overflow_left + 5 * scale..overflow_right - 5 * scale)
                    .any(|x| {
                        (331 * scale..338 * scale)
                            .any(|y| distance(image[(x, y)].0, muted_text) <= 6)
                    });
                assert!(
                    distance(image[((tag_left + tag_right) / 2, 329 * scale)].0, fill) > 5
                        && distance(
                            image[((overflow_left + overflow_right) / 2, 329 * scale)].0,
                            fill
                        ) <= 2
                        && has_overflow_label,
                    "expected a colored tag followed by a labeled muted overflow badge ({name})"
                );
                let padding_edge = (width as u32 * 32 / 100 - 14) * scale;
                assert!(
                    (padding_edge - 3 * scale..=padding_edge).contains(&overflow_right)
                        && (23 * scale..=25 * scale).contains(&(overflow_right - overflow_left))
                        && distance(image[(overflow_right - scale, y)].0, fill) > 20,
                    "expected a full +1 badge against the padding edge at {padding_edge}, got {overflow_left}..{overflow_right} ({name})"
                );
            }
            if narrow {
                continue;
            }
            if width == 1120. {
                for (pane, span) in [("list", 146..348), ("editor", 370..1108)] {
                    let bg = image[(span.start * scale, 14 * scale)];
                    let has_ink = (span.start * scale..span.end * scale)
                        .any(|x| (14 * scale..34 * scale).any(|y| image[(x, y)] != bg));
                    assert!(!has_ink, "{pane} titlebar should be empty ({name})");
                }
                let layout = (colors.layout << 8).to_be_bytes();
                for (part, span) in [("icon", 8..30), ("label", 30..112)] {
                    assert!(
                        (span.start * scale..span.end * scale).any(|x| (153 * scale..171 * scale)
                            .any(|y| distance(image[(x, y)].0, layout) <= 6)),
                        "layout {part} should use the layout accent ({name})"
                    );
                }
                let mut ink = false;
                for y in 151 * scale..165 * scale {
                    for x in 146 * scale..348 * scale {
                        let fallback = image[(x, y)];
                        ink |= fallback != image[(146 * scale, y)];
                        assert_eq!(
                            image[(x, y + 94 * scale)],
                            fallback,
                            "description should match the blank-description fallback"
                        );
                    }
                }
                assert!(ink);
                for (shortcut, stem) in [("cmd-p", "commands"), ("cmd-o", "quick-open")] {
                    let press = |app: &mut HeadlessAppContext, key: &'static str| {
                        app.update_window(shell.into(), |_, window, cx| {
                            assert!(
                                window.dispatch_keystroke(gpui::Keystroke::parse(key).unwrap(), cx)
                            );
                            window.draw(cx).clear(cx);
                        })
                    };
                    press(&mut app, shortcut)?;
                    let popup = app.capture_screenshot(shell.into())?;
                    if let Some(output) = std::env::var_os("NOIETS_CAPTURE_DIR") {
                        popup.save(
                            std::path::PathBuf::from(output).join(format!("{stem}-{name}.png")),
                        )?;
                    }
                    assert_ne!(
                        popup[(305 * scale, 162 * scale)],
                        image[(305 * scale, 162 * scale)]
                    );
                    for row in 0..if shortcut == "cmd-p" { 3 } else { 2 } {
                        let center = 171 + row * 42;
                        let color = match (shortcut, row) {
                            ("cmd-o", 0) => Some(layout),
                            ("cmd-o", _) => Some((colors.muted << 8).to_be_bytes()),
                            _ => None,
                        };
                        let ink = ((center - 9) * scale..(center + 9) * scale)
                            .map(|y| {
                                (301 * scale..319 * scale)
                                    .filter(|&x| {
                                        let pixel = popup[(x, y)].0;
                                        match color {
                                            Some(color) => distance(pixel, color) <= 6,
                                            None => distance(pixel, popup[(297 * scale, y)].0) > 24,
                                        }
                                    })
                                    .count()
                            })
                            .sum::<usize>();
                        assert!(
                            ink >= (142 * scale * scale) as usize,
                            "{stem} row {row}: expected a filled icon, got {ink} matching pixels at {scale}x ({name})"
                        );
                    }
                    press(&mut app, "escape")?;
                }
                for (row, icon, label, icon_min, label_min) in
                    [(62, 8..29, 29..100, 14, 33), (234, 18..39, 39..100, 16, 18)]
                {
                    let ink_width = |span: std::ops::Range<u32>| {
                        let mut ink = (span.start * scale..span.end * scale).filter(|&x| {
                            ((row - 12) * scale..(row + 12) * scale).any(|y| {
                                (0..3).any(|c| image[(x, y)][c].abs_diff(image[(0, y)][c]) >= 12)
                            })
                        });
                        ink.next()
                            .map_or(0, |first| ink.next_back().unwrap_or(first) - first + 1)
                    };
                    let (icon_width, label_width) = (ink_width(icon), ink_width(label));
                    assert!(
                        icon_width >= icon_min * scale && label_width >= label_min * scale,
                        "small navigation row at y={row}: ink widths {icon_width}/{label_width} at {scale}x"
                    );
                }
            }
            let icon_left = |row| {
                let y = image.height() * row / 550;
                (0..image.width() * 12 / 100)
                    .find(|&x| image[(x, y)] != image[(0, y)])
                    .unwrap()
            };
            assert_eq!(
                icon_left(162u32),
                icon_left(206u32),
                "vault and layout icons must align"
            );
            assert!(
                icon_left(290u32) > icon_left(234u32) && icon_left(234u32) > icon_left(206u32),
                "subfolders must be indented"
            );
            let y = image.height() - 20;
            for percent in [12, 32] {
                let x = image.width() * percent / 100;
                if width * 0.12 < 80. && percent == 12 {
                    assert!((x - 3..=x + 1).all(|i| image[(i, 20)] == image[(x + 5, 20)]));
                }
                assert!(
                    (x - 3..=x + 1).any(|i| image[(i, y)] != image[(x - 5, y)]
                        && image[(i, y)] != image[(x + 5, y)]),
                    "missing divider at {percent}% of {width}px"
                );
            }
        }
        if narrow {
            app.update_window(shell.into(), |_, w, _| w.remove_window())?;
            continue;
        }
        let click = |app: &mut HeadlessAppContext, x, y| {
            app.update_window(shell.into(), |_, w, cx| {
                let position = point(px(x), px(y));
                w.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
                w.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
                w.draw(cx).clear(cx);
            })
        };
        let move_to = |app: &mut HeadlessAppContext, x, y| {
            app.update_window(shell.into(), |_, w, cx| {
                w.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: point(px(x), px(y)),
                        ..Default::default()
                    }),
                    cx,
                );
                w.draw(cx).clear(cx);
            })
        };
        let nav_width = width * 0.12;
        let arrow_x = nav_width - 15.;
        let arrow_ink = |app: &mut HeadlessAppContext, row: u32| -> gpui::Result<Vec<(u32, u32)>> {
            let image = app.capture_screenshot(shell.into())?;
            let left = ((arrow_x - 6.) / width * image.width() as f32) as u32;
            let right = ((arrow_x + 6.) / width * image.width() as f32) as u32;
            let top = image.height() * (row - 6) / 550;
            let bottom = image.height() * (row + 6) / 550;
            let mut ink = Vec::new();
            for y in top..bottom {
                for x in left..right {
                    if image[(x, y)] != image[(x, top)] {
                        ink.push((x, y));
                    }
                }
            }
            Ok(ink)
        };
        let pixels = |app: &mut HeadlessAppContext, x1, x2, y1, y2| -> gpui::Result<Vec<_>> {
            let image = app.capture_screenshot(shell.into())?;
            let mut pixels = Vec::new();
            for y in image.height() * y1 / 550..image.height() * y2 / 550 {
                for x in image.width() * x1 / 100..image.width() * x2 / 100 {
                    pixels.push(image[(x, y)]);
                }
            }
            Ok(pixels)
        };
        let list_rows = |app: &mut HeadlessAppContext| pixels(app, 13, 31, 96, 420);
        let row_fill = |app: &mut HeadlessAppContext, y: u32| pixels(app, 10, 11, y - 11, y - 9);
        let root_label = |app: &mut HeadlessAppContext| pixels(app, 1, 9, 197, 215);
        let shape = |ink: &[(u32, u32)], name| {
            assert!(!ink.is_empty(), "missing {name} chevron ink");
            let w = ink.iter().map(|&(x, _)| x);
            let h = ink.iter().map(|&(_, y)| y);
            (
                w.clone().max().unwrap() - w.min().unwrap(),
                h.clone().max().unwrap() - h.min().unwrap(),
            )
        };
        move_to(&mut app, width * 0.5, 350.)?;
        assert!(!arrow_ink(&mut app, 262)?.is_empty(), "selected branch");
        assert!(arrow_ink(&mut app, 206)?.is_empty(), "unhovered branch");
        move_to(&mut app, nav_width * 0.3, 206.)?;
        let down = arrow_ink(&mut app, 206)?;
        let (w, h) = shape(&down, "open");
        assert!(w > h, "hovered open branch must point down");
        let advance = |app: &mut HeadlessAppContext, ms| {
            app.advance_clock(std::time::Duration::from_millis(ms));
            app.update_window(shell.into(), |_, w, cx| w.draw(cx).clear(cx))
        };
        let subtree = |app: &mut HeadlessAppContext| pixels(app, 1, 9, 220, 300);
        let notes_list = list_rows(&mut app)?;
        let idle = row_fill(&mut app, 62)?;
        let active = row_fill(&mut app, 262)?;
        assert_ne!(active, idle, "active folder must have a fill");
        let label = root_label(&mut app)?;
        let open = subtree(&mut app)?;
        click(&mut app, arrow_x, 206.)?;
        assert_eq!(
            arrow_ink(&mut app, 206)?,
            down,
            "closing snapped the chevron"
        );
        advance(&mut app, 80)?;
        let closing = subtree(&mut app)?;
        let turning = arrow_ink(&mut app, 206)?;
        assert_ne!(
            closing, open,
            "subtree must start closing before it settles"
        );
        assert_ne!(turning, down, "chevron must turn before it settles");
        click(&mut app, nav_width * 0.4, 234.)?;
        assert!(
            list_rows(&mut app)? == notes_list,
            "closing row still selectable"
        );
        move_to(&mut app, arrow_x, 206.)?;
        click(&mut app, arrow_x, 206.)?;
        assert_eq!(subtree(&mut app)?, closing, "reversal snapped the subtree");
        assert_eq!(
            arrow_ink(&mut app, 206)?,
            turning,
            "reversal snapped the chevron"
        );
        advance(&mut app, 200)?;
        assert_eq!(subtree(&mut app)?, open);
        assert_eq!(arrow_ink(&mut app, 206)?, down);
        click(&mut app, arrow_x, 206.)?;
        advance(&mut app, 200)?;
        let closed = subtree(&mut app)?;
        assert_ne!(closed, closing, "subtree disappeared before the midpoint");
        let right = arrow_ink(&mut app, 206)?;
        let (w, h) = shape(&right, "closed");
        assert!(h > w, "hovered closed branch must point right");
        assert_ne!(right, turning);
        assert!(
            list_rows(&mut app)? == notes_list,
            "toggle changed selection"
        );
        assert_eq!(
            root_label(&mut app)?,
            label,
            "toggle moved the root label or icon"
        );
        click(&mut app, arrow_x, 206.)?;
        advance(&mut app, 80)?;
        let opening = subtree(&mut app)?;
        assert_ne!(opening, closed, "subtree must begin to open");
        assert_ne!(opening, open, "subtree opened before the midpoint");
        advance(&mut app, 200)?;
        assert_eq!(subtree(&mut app)?, open);
        assert_eq!(arrow_ink(&mut app, 206)?, down);
        app.update(|cx| cx.set_reduce_motion(true));
        click(&mut app, arrow_x, 206.)?;
        assert_eq!(
            subtree(&mut app)?,
            closed,
            "reduced motion must close immediately"
        );
        assert_eq!(arrow_ink(&mut app, 206)?, right);
        click(&mut app, arrow_x, 206.)?;
        assert_eq!(
            subtree(&mut app)?,
            open,
            "reduced motion must open immediately"
        );
        assert_eq!(arrow_ink(&mut app, 206)?, down);
        app.update(|cx| cx.set_reduce_motion(false));

        move_to(&mut app, arrow_x, 262.)?;
        let sibling = |app: &mut HeadlessAppContext, y: u32| pixels(app, 1, 9, y - 4, y + 4);
        let zines = sibling(&mut app, 318)?;
        click(&mut app, arrow_x, 262.)?;
        advance(&mut app, 80)?;
        assert!(
            sibling(&mut app, 304)? == zines,
            "sibling did not move during collapse"
        );
        advance(&mut app, 200)?;
        assert!(
            sibling(&mut app, 290)? == zines,
            "sibling did not settle one row up"
        );
        click(&mut app, arrow_x, 262.)?;
        advance(&mut app, 200)?;
        assert!(
            sibling(&mut app, 318)? == zines,
            "sibling did not return after opening"
        );
        move_to(&mut app, arrow_x, 234.)?;
        assert!(arrow_ink(&mut app, 206)?.is_empty(), "hover left branch");
        assert!(arrow_ink(&mut app, 234)?.is_empty(), "hovered leaf");
        click(&mut app, arrow_x, 290.)?;
        assert_eq!(
            Vault::with_cache(&dir, cache.path())?.current_path(),
            Some(Path::new("Notes/Log.md"))
        );
        click(&mut app, width * 0.22, 126.)?;
        assert_eq!(
            Vault::with_cache(&dir, cache.path())?.current_path(),
            Some(Path::new("Notes/Meetings/Friday.md"))
        );
        move_to(&mut app, width * 0.5, 350.)?;
        assert_eq!(row_fill(&mut app, 262)?, idle, "old location kept its fill");
        let meetings = list_rows(&mut app)?;
        click(&mut app, nav_width * 0.4, 62.)?;
        let trash = list_rows(&mut app)?;
        assert!(trash != meetings, "Trash must change the list location");
        assert_eq!(row_fill(&mut app, 62)?, active, "active Trash fill");
        click(&mut app, nav_width * 0.4, 118.)?;
        assert!(
            list_rows(&mut app)? == trash,
            "Templates must stay disabled"
        );
        if width == 1120. {
            let key = |app: &mut HeadlessAppContext, key| {
                app.update_window(shell.into(), |_, w, cx| {
                    assert!(w.dispatch_keystroke(gpui::Keystroke::parse(key).unwrap(), cx));
                    w.draw(cx).clear(cx);
                })
            };
            key(&mut app, "cmd-p")?;
            click(&mut app, 510., 293.)?;
            key(&mut app, "enter")?;
            advance(&mut app, 220)?;
            let hidden = app.capture_screenshot(shell.into())?;
            let edge = hidden.width() * 12 / 100;
            assert!((edge - 3..=edge + 1).all(|i| hidden[(i, 20)] == hidden[(edge + 5, 20)]));
            for k in ["cmd-p", "s", "i", "d", "e", "enter"] {
                key(&mut app, k)?;
            }
            advance(&mut app, 220)?;
            click(&mut app, 85., 90.)?;
            click(&mut app, width * 0.32 - 50., 95.)?;
            for letter in ["l", "o", "g", "enter"] {
                key(&mut app, letter)?;
            }
            let saved = layouts.load()?;
            assert_eq!(saved.len(), 2);
            assert_eq!(saved[1].name, "log");
            layouts.save(&saved[..1])?;
        }
        app.update_window(shell.into(), |_, w, _| w.remove_window())?;
    }
    let mut vault = Vault::with_cache(&dir, cache.path())?;
    vault.open_note("Notes/Log.md")?;
    let mut prompts = TestApp::new();
    let mut shell = prompts.open_window(|w, cx| {
        WritingWindow::with_layouts(vault, "Log".into(), |_| Ok(layouts), w, cx)
    });
    for y in [62., 90., 118., 162., 206.] {
        shell.simulate_click(point(px(32.), px(y)), MouseButton::Right);
        assert!(!prompts.has_pending_prompt(), "unexpected prompt at {y}");
        if y == 206. {
            shell.simulate_keystroke("escape");
        }
    }
    for y in [234., 262.] {
        shell.simulate_click(point(px(32.), px(y)), MouseButton::Right);
        assert!(
            !prompts.has_pending_prompt(),
            "right-click must only open a menu"
        );
        shell.simulate_keystrokes("down down down enter");
        assert!(prompts.has_pending_prompt(), "missing folder prompt at {y}");
        prompts.simulate_prompt_answer("Cancel");
        prompts.run_until_parked();
    }
    assert!(dir.join("Art").exists());
    assert!(dir.join("Notes/Log.md").exists());
    let mut vault = Vault::with_cache(&dir, cache.path())?;
    vault.open_note("Notes/Log.md")?;
    let shell = app.open_window(size(px(1000.), px(550.)), |w, cx| {
        cx.new(|cx| {
            WritingWindow::with_layouts_and_settings(
                vault,
                "Log".into(),
                |_| Ok(LayoutStore::new(root.path())),
                cache.path().join("vim.toml"),
                w,
                cx,
            )
        })
    })?;
    app.update_window(shell.into(), |_, w, _| w.activate_window())?;
    app.run_until_parked();
    for palette in [theme::KODA_GLADE, theme::KODA_MOSS] {
        app.update_window(shell.into(), |_, w, cx| {
            cx.set_global(palette);
            w.refresh();
            w.draw(cx).clear(cx);
        })?;
        let status = |app: &mut HeadlessAppContext| -> gpui::Result<_> {
            let image = app.capture_screenshot(shell.into())?;
            let scale = image.width() / 1000;
            if palette == theme::KODA_MOSS {
                assert_eq!(
                    image[(970 * scale, 515 * scale)].0,
                    u32::from(gpui::rgb(DARK_LIST_BG)).to_be_bytes(),
                    "Vim indicator background"
                );
            }
            let ink = |x: std::ops::Range<u32>, y: std::ops::Range<u32>| {
                let bg = image[(x.start * scale, y.start * scale)];
                x.filter(|&i| y.clone().any(|j| image[(i * scale, j * scale)] != bg))
                    .count()
            };
            Ok((
                ink(880..995, 500..540) > 50,
                ink(6..110, 500..540) > 50 || ink(326..430, 500..540) > 50,
                ink(610..710, 500..540) > 10 || ink(880..995, 10..38) > 10,
            ))
        };
        assert_eq!(
            status(&mut app)?,
            (true, false, false),
            "Vim status in the writing pane only"
        );
        for visible in [false, true] {
            for key in ["cmd-p", "s", "i", "d", "e", "enter"] {
                app.update_window(shell.into(), |_, w, cx| {
                    assert!(w.dispatch_keystroke(gpui::Keystroke::parse(key).unwrap(), cx));
                    w.draw(cx).clear(cx);
                })?;
            }
            app.advance_clock(std::time::Duration::from_millis(220));
            app.update_window(shell.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            assert_eq!(
                status(&mut app)?,
                (true, false, false),
                "sidebar visible: {visible}"
            );
        }
        let border = |app: &mut HeadlessAppContext, ms| -> gpui::Result<_> {
            app.advance_clock(std::time::Duration::from_millis(ms));
            app.update_window(shell.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            let image = app.capture_screenshot(shell.into())?;
            Ok([60, 220, 660].map(|x| {
                image[(
                    x * image.width() / 1000,
                    image.height() - image.height() * 7 / 550,
                )]
            }))
        };
        if let Some(output) = std::env::var_os("NOIETS_CAPTURE_DIR") {
            let output = std::path::PathBuf::from(output);
            let name = if palette.bg == theme::KODA_GLADE.bg {
                "light"
            } else {
                "dark"
            };
            app.capture_screenshot(shell.into())?
                .save(output.join(format!("writing-indicator-{name}.png")))?;
            app.update_window(shell.into(), |_, w, cx| {
                w.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        position: point(px(35.), px(234.)),
                        button: MouseButton::Right,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
                w.draw(cx).clear(cx);
            })?;
            app.capture_screenshot(shell.into())?
                .save(output.join(format!("sidebar-menu-{name}.png")))?;
            app.update_window(shell.into(), |_, w, cx| {
                w.dispatch_keystroke(gpui::Keystroke::parse("escape").unwrap(), cx);
                w.draw(cx).clear(cx);
            })?;
        }
        let base = border(&mut app, 0)?;
        for (key, pane) in [("ctrl-h", 1), ("ctrl-h", 0), ("ctrl-l", 1), ("l", 2)] {
            app.update_window(shell.into(), |_, w, cx| {
                assert!(w.dispatch_keystroke(gpui::Keystroke::parse(key).unwrap(), cx))
            })?;
            let peak = border(&mut app, 80)?;
            for i in 0..3 {
                assert_eq!(
                    peak[i] != base[i],
                    i == pane,
                    "{key} destination {pane}, sampled {i}"
                );
            }
            let fading = border(&mut app, 100)?;
            assert_ne!(peak[pane], fading[pane]);
            assert_ne!(base[pane], fading[pane]);
        }
        assert_eq!(base, border(&mut app, 240)?);
        app.update_window(shell.into(), |_, w, cx| {
            w.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: point(px(705.), px(450.)),
                    ..Default::default()
                }),
                cx,
            );
            w.draw(cx).clear(cx);
        })?;
        let bg = gpui::rgb(palette.bg);
        let (nav, list) = if palette == theme::KODA_MOSS {
            (bg, gpui::rgb(DARK_LIST_BG))
        } else {
            (bg.blend(gpui::rgb(palette.marker).opacity(0.08)), bg)
        };
        let primary = gpui::rgb(palette.heading).opacity(0.20);
        let (art, notes, day, log) = (234, 262, 282, 376);
        for (keys, tree, note) in [
            ("", None, log),
            ("ctrl-h k", None, day),
            ("ctrl-l", None, log),
            ("ctrl-h", None, day),
            ("ctrl-h", Some(notes), log),
            ("k", Some(art), log),
            ("ctrl-l", None, day),
            ("ctrl-h", Some(art), log),
            ("j ctrl-l j ctrl-l", None, log),
        ] {
            for key in keys.split_whitespace() {
                app.update_window(shell.into(), |_, w, cx| {
                    assert!(w.dispatch_keystroke(gpui::Keystroke::parse(key).unwrap(), cx));
                    w.draw(cx).clear(cx);
                })?;
            }
            let image = app.capture_screenshot(shell.into())?;
            let scale = image.width() / 1000;
            for (x, y, base, selected) in [
                (70, art - 11, nav, tree == Some(art)),
                (70, notes - 11, nav, tree.unwrap_or(notes) == notes),
                (130, day, list, note == day),
                (130, log, list, note == log),
            ] {
                let actual = image[(x * scale, y * scale)].0;
                let expected =
                    u32::from(if selected { base.blend(primary) } else { base }).to_be_bytes();
                assert!(
                    (0..3).all(|i| actual[i].abs_diff(expected[i]) <= 1),
                    "after {keys:?} at {x},{y}: got {actual:?}, expected {expected:?}"
                );
            }
        }
    }
    let status_settings = cache.path().join("vim.toml");
    for width in [360u32, 640, 1120] {
        let wide = width == 1120;
        if wide {
            for n in 0..20 {
                fs::create_dir(dir.join(format!("Scroll {n:02}")))?;
            }
        }
        let mut vault = Vault::with_cache(&dir, cache.path())?;
        vault.open_note("Notes/Log.md")?;
        let shell = app.open_window(size(px(width as f32), px(550.)), |w, cx| {
            cx.new(|cx| {
                WritingWindow::with_layouts_and_settings(
                    vault,
                    "Log".into(),
                    |_| Ok(LayoutStore::new(root.path())),
                    status_settings.clone(),
                    w,
                    cx,
                )
            })
        })?;
        app.update_window(shell.into(), |_, w, cx| {
            w.activate_window();
            w.draw(cx).clear(cx);
        })?;
        let key = |app: &mut HeadlessAppContext, key| {
            app.update_window(shell.into(), |_, w, cx| {
                w.dispatch_keystroke(gpui::Keystroke::parse(key).unwrap(), cx);
                w.draw(cx).clear(cx);
            })
        };
        let status = |app: &mut HeadlessAppContext| -> gpui::Result<u32> {
            let image = app.capture_screenshot(shell.into())?;
            let scale = image.width() / width;
            let start = width * 32 / 100;
            let span = |left, right, rows: std::ops::Range<u32>| {
                let mut ink = (left..right).filter(|&x| {
                    rows.clone()
                        .any(|y| image[(x * scale, y * scale)] != image[(left * scale, y * scale)])
                });
                ink.next()
                    .map(|first| (first, ink.next_back().unwrap_or(first)))
            };
            let badge = span(start + 4, width - 4, 508..540);
            if let Some((left, right)) = badge {
                assert!(
                    (14..=16).contains(&(width - right)) && left > width - 165,
                    "Expected a compact lower-right badge, got {left}..{right} at {width}px"
                );
            }
            Ok(badge.map_or(0, |(left, right)| right - left + 1))
        };
        let normal = status(&mut app)?;
        assert!(
            (60..=86).contains(&normal),
            "clipped NORMAL at {width}px ({normal}px of ink)"
        );
        key(&mut app, "i")?;
        assert!(status(&mut app)? >= 34, "clipped INSERT at {width}px");
        for k in ["escape", ":", "4", "2"] {
            key(&mut app, k)?;
        }
        assert!(
            status(&mut app)? >= normal + 16,
            "clipped NORMAL :42 at {width}px"
        );
        for k in ["escape", "ctrl-h", "ctrl-h"] {
            key(&mut app, k)?;
        }
        let tree = status(&mut app)?;
        assert!(tree >= normal + 26, "clipped TREE · NORMAL at {width}px");
        let region = |app: &mut HeadlessAppContext,
                      x: std::ops::Range<u32>,
                      y: std::ops::Range<u32>|
         -> gpui::Result<Vec<_>> {
            let image = app.capture_screenshot(shell.into())?;
            let scale = image.width() / width;
            Ok((y.start * scale..y.end * scale)
                .flat_map(|y| (x.start * scale..x.end * scale).map(move |x| (x, y)))
                .map(|p| image[p])
                .collect())
        };
        if wide {
            let nav = 12..width * 12 / 100 - 12;
            let rows = region(&mut app, nav.clone(), 55..75)?;
            let writing = width * 32 / 100 + 12..width - 12;
            let footer = region(&mut app, writing.clone(), 506..538)?;
            key(&mut app, "shift-g")?;
            assert_ne!(
                region(&mut app, nav.clone(), 55..75)?,
                rows,
                "tree did not scroll"
            );
            assert_eq!(
                region(&mut app, writing, 506..538)?,
                footer,
                "footer moved while scrolling"
            );
        } else {
            let list = width * 12 / 100 + 3..width * 32 / 100 - 3;
            let notes = region(&mut app, list.clone(), 96..420)?;
            for k in ["g", "g", "enter"] {
                key(&mut app, k)?;
            }
            assert!(
                region(&mut app, list, 96..420)? != notes,
                "tree keys did not select Trash"
            );
        }
        app.update_window(shell.into(), |_, w, _| w.remove_window())?;
    }
    vim_sidebar()?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn sidebar_resize() -> gpui::Result<()> {
    use gpui::{
        AppContext, HeadlessAppContext, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent,
        MouseUpEvent, PlatformInput, point, px, size,
    };
    use noiets::WritingWindow;
    use noiets_core::Vault;
    use noiets_editor::theme;
    use noiets_store::{LayoutStore, Settings, SidebarWidth::Percent};
    use std::{fs, path::Path};

    let state = tempfile::tempdir()?;
    let settings = state.path().join("settings.toml");
    let initial = "# shared settings\nautosave = true # keep\nvim = true\n[future]\nvalue = 3\n";
    fs::write(&settings, initial)?;
    let first = tempfile::tempdir()?;
    let second = tempfile::tempdir()?;
    let text = format!(
        "Keep this note\n\n---\n\n{}",
        "The ferry is ready to leave the pier. ".repeat(4)
    );
    for root in [&first, &second] {
        fs::write(root.path().join("Home.md"), &text)?;
        fs::write(root.path().join("Another.md"), "Do not open this note")?;
    }
    let mut app = HeadlessAppContext::with_platform(
        gpui_platform::current_platform(true).text_system(),
        std::sync::Arc::new(()),
        gpui_platform::current_headless_renderer,
    );
    app.update(|cx| -> gpui::Result<()> {
        noiets::bind_keys(cx);
        theme::register_fonts(cx)?;
        cx.set_global(theme::KODA_GLADE);
        Ok(())
    })?;
    let open = |app: &mut HeadlessAppContext, root: &Path, width| -> gpui::Result<_> {
        let mut vault = Vault::with_cache(root, state.path())?;
        vault.open_note("Home.md")?;
        let shell = app.open_window(size(px(width), px(550.)), |w, cx| {
            cx.new(|cx| {
                WritingWindow::with_layouts_and_settings(
                    vault,
                    "Home".into(),
                    |_| Ok(LayoutStore::new(state.path())),
                    settings.clone(),
                    w,
                    cx,
                )
            })
        })?;
        app.update_window(shell.into(), |_, w, cx| {
            w.activate_window();
            w.draw(cx).clear(cx);
        })?;
        Ok(shell.into())
    };
    let dividers =
        |app: &mut HeadlessAppContext, shell, width: u32, edges: [u32; 2]| -> gpui::Result<()> {
            let image = app.capture_screenshot(shell)?;
            let scale = image.width() / width;
            let y = image.height() - 20;
            for x in edges {
                let x = x * scale;
                assert!(
                    (x - 3..=x + 1).any(|i| image[(i, y)] != image[(x - 5, y)]
                        && image[(i, y)] != image[(x + 5, y)]),
                    "missing divider at {}px in {width}px window",
                    x / scale
                );
            }
            Ok(())
        };
    let shell = open(&mut app, first.path(), 1000.)?;
    let event = |app: &mut HeadlessAppContext, shell, input| {
        app.update_window(shell, |_, w, cx| {
            w.dispatch_event(input, cx);
            w.draw(cx).clear(cx);
        })
    };
    let down = |x, y| {
        PlatformInput::MouseDown(MouseDownEvent {
            position: point(px(x), px(y)),
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        })
    };
    let drag = |x, y| {
        PlatformInput::MouseMove(MouseMoveEvent {
            position: point(px(x), px(y)),
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        })
    };
    let up = |x, y| {
        PlatformInput::MouseUp(MouseUpEvent {
            position: point(px(x), px(y)),
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        })
    };
    let focus = app.update_window(shell, |_, w, cx| w.focused(cx))?;
    assert!(focus.is_some());
    dividers(&mut app, shell, 1000, [120, 320])?;
    event(&mut app, shell, down(120., 100.))?;
    event(&mut app, shell, up(120., 100.))?;
    assert_eq!(fs::read_to_string(&settings)?, initial);
    event(&mut app, shell, down(120., 100.))?;
    event(&mut app, shell, drag(190., 170.))?;
    dividers(&mut app, shell, 1000, [190, 390])?;
    assert_eq!(fs::read_to_string(&settings)?, initial);
    event(&mut app, shell, up(190., 570.))?;
    let after_navigation = fs::read_to_string(&settings)?;
    let prefs = Settings::load(&settings)?;
    assert_eq!(
        (prefs.navigation_width, prefs.notes_width),
        (Some(Percent(19.)), None)
    );

    event(&mut app, shell, down(390., 23.))?;
    event(&mut app, shell, drag(475., 170.))?;
    dividers(&mut app, shell, 1000, [190, 475])?;
    assert_eq!(fs::read_to_string(&settings)?, after_navigation);
    Settings::update(&settings, |s| s.transparency = true)?;
    event(&mut app, shell, up(490., 170.))?;
    assert_eq!(app.update_window(shell, |_, w, cx| w.focused(cx))?, focus);
    let current = Vault::with_cache(first.path(), state.path())?;
    assert_eq!(current.current_path(), Some(Path::new("Home.md")));
    assert_eq!(fs::read_to_string(first.path().join("Home.md"))?, text);
    let saved = fs::read_to_string(&settings)?;
    assert!(saved.contains("autosave = true # keep"));
    assert!(saved.contains("[future]\nvalue = 3"));
    let prefs = Settings::load(&settings)?;
    assert!(prefs.autosave && prefs.vim && prefs.transparency);
    assert_eq!(
        (prefs.navigation_width, prefs.notes_width),
        (Some(Percent(19.)), Some(Percent(30.)))
    );

    let toggle = |app: &mut HeadlessAppContext, shell| -> gpui::Result<_> {
        for key in ["cmd-p", "s", "i", "d", "e", "enter"] {
            app.update_window(shell, |_, w, cx| {
                assert!(w.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx));
                w.draw(cx).clear(cx);
            })?;
        }
        Ok(())
    };
    let writing_edge = |app: &mut HeadlessAppContext, ms| -> gpui::Result<f32> {
        app.advance_clock(std::time::Duration::from_millis(ms));
        app.update_window(shell, |_, w, cx| w.draw(cx).clear(cx))?;
        let image = app.capture_screenshot(shell)?;
        let scale = image.width() / 1000;
        let x = (0..700 * scale)
            .rev()
            .find(|&x| (88 * scale..110 * scale).any(|y| image[(x, y)].0[0] < 120))
            .expect("visible first line");
        Ok(x as f32 / scale as f32)
    };
    let check_padding = |app: &mut HeadlessAppContext, shell, width| -> gpui::Result<()> {
        let image = app.capture_screenshot(shell)?;
        let scale = image.width() / width;
        let mut rule = (0..image.width())
            .filter(|&x| (140 * scale..146 * scale).any(|y| image[(x, y)] != image[(0, y)]));
        let left = rule.next().unwrap();
        let right = image.width() - rule.next_back().unwrap() - 1;
        for margin in [left, right] {
            assert!(
                margin.abs_diff(image.width() / 10) <= scale,
                "margin {margin} at {width}px"
            );
        }
        Ok(())
    };
    let open_edge = writing_edge(&mut app, 0)?;
    let closed_edge = open_edge - (490. + 24. - 100.);
    toggle(&mut app, shell)?;
    assert_eq!(writing_edge(&mut app, 0)?, open_edge);
    let middle = writing_edge(&mut app, 80)?;
    assert!(middle < open_edge && middle > closed_edge);
    toggle(&mut app, shell)?;
    assert_eq!(writing_edge(&mut app, 0)?, middle);
    assert_eq!(writing_edge(&mut app, 220)?, open_edge);
    event(&mut app, shell, down(190., 100.))?;
    event(&mut app, shell, drag(210., 100.))?;
    toggle(&mut app, shell)?;
    dividers(&mut app, shell, 1000, [210, 510])?;
    event(&mut app, shell, up(190., 100.))?;
    assert_eq!(writing_edge(&mut app, 220)?, closed_edge);
    check_padding(&mut app, shell, 1000)?;
    let hidden = app.capture_screenshot(shell)?;
    let scale = hidden.width() / 1000;
    let ink = |y| (100 * scale..900 * scale).any(|x| hidden[(x, y)].0[0] < 120);
    assert!((198 * scale..220 * scale).any(ink));
    assert!(
        !(220 * scale..242 * scale).any(ink),
        "paragraph should fit on two lines"
    );
    assert_eq!(
        hidden[(189 * scale, 530 * scale)],
        hidden[(191 * scale, 530 * scale)]
    );
    toggle(&mut app, shell)?;
    app.update_window(shell, |_, w, cx| {
        assert!(w.dispatch_keystroke(Keystroke::parse("ctrl-h").unwrap(), cx));
        w.draw(cx).clear(cx);
    })?;
    assert_ne!(app.update_window(shell, |_, w, cx| w.focused(cx))?, focus);
    dividers(&mut app, shell, 1000, [190, 490])?;
    app.update(|cx| cx.set_reduce_motion(true));
    toggle(&mut app, shell)?;
    assert_eq!(writing_edge(&mut app, 0)?, closed_edge);
    toggle(&mut app, shell)?;
    assert_eq!(writing_edge(&mut app, 0)?, open_edge);
    dividers(&mut app, shell, 1000, [190, 490])?;
    app.update_window(shell, |_, w, _| w.remove_window())?;
    let narrow = open(&mut app, second.path(), 360.)?;
    dividers(&mut app, narrow, 360, [60, 160])?;
    toggle(&mut app, narrow)?;
    check_padding(&mut app, narrow, 360)?;
    app.update_window(narrow, |_, w, _| w.remove_window())?;
    for width in [740, 1480] {
        let view = open(&mut app, second.path(), width as f32)?;
        dividers(
            &mut app,
            view,
            width,
            [19, 49].map(|p| (width * p + 50) / 100),
        )?;
        toggle(&mut app, view)?;
        check_padding(&mut app, view, width)?;
        app.update_window(view, |_, w, _| w.remove_window())?;
    }
    let wide = open(&mut app, second.path(), 1120.)?;
    dividers(&mut app, wide, 1120, [213, 549])?;
    assert_eq!(fs::read_to_string(&settings)?, saved);

    event(&mut app, wide, down(213., 300.))?;
    event(&mut app, wide, drag(-20., 300.))?;
    dividers(&mut app, wide, 1120, [72, 408])?;
    event(&mut app, wide, up(-20., 300.))?;
    event(&mut app, wide, down(408., 300.))?;
    event(&mut app, wide, drag(1180., 300.))?;
    dividers(&mut app, wide, 1120, [72, 647])?;
    event(&mut app, wide, up(1180., 300.))?;
    let prefs = Settings::load(&settings)?;
    assert_eq!(
        (prefs.navigation_width, prefs.notes_width),
        (Some(Percent(6.429)), Some(Percent(51.339)))
    );
    fs::File::open(&settings)?.set_modified(std::time::SystemTime::UNIX_EPOCH)?;
    let modified = fs::metadata(&settings)?.modified()?;
    event(&mut app, wide, down(647., 300.))?;
    event(&mut app, wide, up(1180., 300.))?;
    assert_eq!(fs::metadata(&settings)?.modified()?, modified);
    Ok(())
}

#[cfg(target_os = "macos")]
fn vim_sidebar() -> gpui::Result<()> {
    use gpui::TestApp;
    use noiets::WritingWindow;
    use noiets_core::Vault;
    use noiets_store::{LayoutStore, Settings};
    use std::{fs, path::Path};

    let root = tempfile::tempdir()?;
    let cache = tempfile::tempdir()?;
    let settings = cache.path().join("settings.toml");
    let dir = root.path();
    fs::create_dir_all(dir.join("Work/Team"))?;
    let table = "| A | B |\n| --- | --- |\n| one | two |";
    fs::write(dir.join("Home.md"), table)?;
    fs::write(dir.join("Work/Plan.md"), "Plan")?;
    fs::write(dir.join("Work/Team/Details.md"), "Details")?;
    let mut vault = Vault::with_cache(dir, cache.path())?;
    vault.open_note("Home.md")?;
    let mut app = TestApp::new();
    app.update(noiets::bind_keys);
    let mut shell = app.open_window(|w, cx| {
        WritingWindow::with_layouts_and_settings(
            vault,
            "Home".into(),
            |_| Ok(LayoutStore::new(cache.path())),
            settings.clone(),
            w,
            cx,
        )
    });
    let current = || {
        Vault::with_cache(dir, cache.path())
            .unwrap()
            .current_path()
            .unwrap()
            .to_owned()
    };
    assert!(!settings.exists());
    shell.simulate_keystrokes("ctrl-l ctrl-w h ctrl-h j l l ctrl-l");
    assert_eq!(current(), Path::new("Home.md"));
    shell.simulate_keystroke("l");
    assert_eq!(current(), Path::new("Work/Plan.md"));
    shell.simulate_keystrokes("ctrl-h ctrl-h j h j l ctrl-l");
    shell.simulate_keystroke("/");
    shell.simulate_input("Details");
    shell.simulate_keystroke("enter");
    assert_eq!(current(), Path::new("Work/Plan.md"));
    shell.simulate_keystrokes("escape g g enter");
    assert_eq!(current(), Path::new("Work/Team/Details.md"));
    assert_eq!(fs::read_to_string(dir.join("Home.md"))?, table);
    shell.simulate_keystrokes("cmd-p v i m enter");
    assert!(!Settings::load(&settings)?.vim);
    let single_path = dir.join("Single.md");
    fs::write(&single_path, "Original")?;
    let mut vault = Vault::open_file(&single_path)?;
    vault.edit("Draft")?;
    let settings_file = cache.path().join("single-file.toml");
    let mut single = app.open_window(|w, cx| {
        WritingWindow::with_layouts_and_settings(
            vault,
            "Home".into(),
            |_| unreachable!(),
            settings_file.clone(),
            w,
            cx,
        )
    });
    single.simulate_keystrokes("cmd-p v i m enter");
    assert!(!Settings::load(&settings_file)?.vim);
    let reopened_path = dir.join("Reopened.md");
    fs::write(&reopened_path, "Original")?;
    let vault = Vault::open_file(&reopened_path)?;
    let mut reopened = app.open_window(|w, cx| {
        WritingWindow::with_layouts_and_settings(
            vault,
            "Home".into(),
            |_| unreachable!(),
            settings_file.clone(),
            w,
            cx,
        )
    });
    reopened.simulate_keystrokes("z cmd-s");
    assert_eq!(fs::read(&reopened_path)?, b"zOriginal");
    single.simulate_keystrokes("cmd-p v i m enter");
    assert!(Settings::load(&settings_file)?.vim);
    reopened.simulate_keystrokes("cmd-p v i m enter g g i x y escape 0 l r q : w enter");
    assert_eq!(fs::read(&reopened_path)?, b"xqzOriginal");
    single.simulate_keystrokes(": q enter");
    assert!(app.has_pending_prompt());
    app.simulate_prompt_answer("Cancel");
    app.run_until_parked();
    assert_eq!(fs::read(&single_path)?, b"Original");
    Ok(())
}
