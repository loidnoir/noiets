use super::*;
use noiets_history::{Change, History};

#[test]
fn utf16_ranges_keep_utf8_boundaries_and_report_the_actual_range() {
    let text = "a🙂e\u{301}";
    let caret = from_utf16(text, 2..2);
    assert_eq!(caret, 1..1);
    let emoji = from_utf16(text, 2..3);
    assert_eq!(&text[emoji.clone()], "🙂");
    assert_eq!(to_utf16(text, emoji), 1..3);
    assert_eq!(from_utf16(text, 3..100), 5..text.len());
}

#[test]
fn composition_updates_are_ephemeral_and_committed_once() {
    let mut history = History::new("A old Z".into());
    let original_selection = Selection { anchor: 5, head: 2 };
    history.set_selection(original_selection).unwrap();

    let mut preedit = Composition::replace(None, history.text(), 2..5, "", "あ🙂");
    preedit.select_marked("あ🙂", Some(1..3));
    assert_eq!(preedit.selection, Selection { anchor: 5, head: 9 });
    assert_eq!(preedit.display_text(history.text()), "A あ🙂 Z");
    assert_eq!(history.text(), "A old Z");

    preedit = Composition::replace(
        Some(&preedit),
        &preedit.display_text(history.text()),
        5..9,
        "",
        "い",
    );
    assert_eq!(preedit.display_text(history.text()), "A あい Z");
    assert_eq!(preedit.marked, 5..8);
    assert!(!history.can_undo());

    let commit = Composition::replace(
        Some(&preedit),
        &preedit.display_text(history.text()),
        5..10,
        "",
        "お",
    );
    history
        .apply(
            EditKind::Command,
            &[Change {
                range: commit.source_range,
                text: &commit.text,
            }],
            commit.selection,
        )
        .unwrap();
    assert_eq!(history.text(), "A あお");
    assert!(history.undo());
    assert_eq!(history.text(), "A old Z");
    assert_eq!(history.selection(), original_selection);
    assert!(!history.can_undo());
    assert!(history.redo());
    assert_eq!(history.text(), "A あお");
}

#[cfg(target_os = "macos")]
mod macos {
    use super::*;
    use gpui::{
        AppContext, HeadlessAppContext, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent,
        MouseUpEvent, NoopTextSystem, PlatformInput, WindowHandle, px, size,
    };
    use noiets_core::Vault;
    use std::{fs, path::Path, sync::Arc, time::Duration};
    use tempfile::tempdir;

    fn with_note(
        original: &str,
        run: impl FnOnce(&mut HeadlessAppContext, WindowHandle<Editor>, &Path) -> gpui::Result<()>,
    ) -> gpui::Result<()> {
        let root = tempdir()?;
        let cache = tempdir()?;
        let file = root.path().join("note.md");
        fs::write(&file, original)?;
        let mut vault = Vault::with_cache(root.path(), cache.path())?;
        vault.open_note("note.md")?;
        let mut app = HeadlessAppContext::new(Arc::new(NoopTextSystem));
        app.update(Editor::bind_keys);
        let editor = app.open_window(size(px(500.), px(300.)), |window, cx| {
            let editor = cx.new(|cx| Editor::new(vault, cx));
            let focus = editor.read(cx).focus.clone();
            window.focus(&focus, cx);
            editor
        })?;
        run(&mut app, editor, &file)
    }

    fn press(
        app: &mut HeadlessAppContext,
        editor: WindowHandle<Editor>,
        key: &'static str,
    ) -> gpui::Result<()> {
        app.update_window(editor.into(), |_, window, cx| {
            assert!(window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx));
        })
    }

    fn image_bytes(format: image::ImageFormat) -> Vec<u8> {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(2, 1, image::Rgba([0x30, 0x20, 0x10, 0x80]))
            .write_to(&mut bytes, format)
            .unwrap();
        bytes.into_inner()
    }

    fn file_entry(path: &Path) -> gpui::ClipboardEntry {
        gpui::ClipboardEntry::ExternalPaths(gpui::ExternalPaths(
            [path.to_owned()].into_iter().collect(),
        ))
    }

    fn pasted_path(text: &str) -> &str {
        let path = text
            .strip_prefix("![](")
            .unwrap()
            .strip_suffix(')')
            .unwrap();
        assert!(path.starts_with(".cache/pasted-"));
        path
    }

    #[test]
    fn cmd_v_copies_the_first_finder_image_over_the_selection_as_one_draft() -> gpui::Result<()> {
        let original = "left selected right";
        with_note(original, |app, editor, file| {
            let source = tempdir()?;
            let finder_path = source.path().join("picture.JPEG");
            let mut encoded = std::io::Cursor::new(Vec::new());
            image::RgbImage::from_pixel(2, 1, image::Rgb([0x30, 0x20, 0x10]))
                .write_to(&mut encoded, image::ImageFormat::Jpeg)?;
            let encoded = encoded.into_inner();
            fs::write(&finder_path, &encoded)?;
            editor.update(app, |e, w, cx| {
                e.set_selected_text_range(5..13, w, cx);
                cx.write_to_clipboard(ClipboardItem {
                    entries: vec![
                        "fallback".to_owned().into(),
                        gpui::ClipboardEntry::ExternalPaths(gpui::ExternalPaths(
                            [finder_path, source.path().join("ignored.png")]
                                .into_iter()
                                .collect(),
                        )),
                    ],
                });
            })?;
            press(app, editor, "cmd-v")?;
            let draft = editor.update(app, |e, _, _| e.display_text().into_owned())?;
            let markup = draft
                .strip_prefix("left ")
                .unwrap()
                .strip_suffix(" right")
                .unwrap();
            let path = pasted_path(markup);
            assert!(path.ends_with(".jpeg"));
            assert_eq!(fs::read(file.parent().unwrap().join(path))?, encoded);
            editor.update(app, |e, _, _| {
                assert_eq!(e.display_selection(), Selection::caret(5 + markup.len()));
                assert!(e.is_dirty());
            })?;
            press(app, editor, "cmd-z")?;
            editor.update(app, |e, _, _| {
                assert_eq!(e.display_text(), original);
                assert_eq!(
                    e.display_selection(),
                    Selection {
                        anchor: 5,
                        head: 13
                    }
                );
                assert!(!e.is_dirty());
            })?;
            press(app, editor, "cmd-shift-z")?;
            editor.update(app, |e, _, _| assert_eq!(e.display_text(), draft))?;
            assert_eq!(fs::read_to_string(file)?, original);
            Ok(())
        })
    }

    #[test]
    fn explicit_paste_works_in_vim_normal_without_enabling_native_typing() -> gpui::Result<()> {
        with_note("", |app, editor, file| {
            editor.update(app, |e, _, cx| {
                e.set_vim(true, cx);
                let bytes = image_bytes(image::ImageFormat::Png);
                cx.write_to_clipboard(ClipboardItem {
                    entries: vec![gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes).into()],
                });
            })?;
            press(app, editor, "cmd-v")?;
            let draft = editor.update(app, |e, _, _| e.display_text().into_owned())?;
            let path = pasted_path(&draft);
            assert!(file.parent().unwrap().join(path).is_file());
            press(app, editor, "u")?;
            editor.update(app, |e, _, _| assert_eq!(e.display_text(), ""))?;
            Ok(())
        })
    }

    #[test]
    fn native_image_paste_converts_to_png_and_replaces_marked_text_in_one_edit() -> gpui::Result<()>
    {
        with_note("selected", |app, editor, file| {
            let tiff = image_bytes(image::ImageFormat::Tiff);
            editor.update(app, |e, w, cx| {
                e.set_selected_text_range(0..8, w, cx);
                e.replace_and_mark_text_in_range(None, "仮", None, w, cx);
                e.paste(
                    ClipboardItem {
                        entries: vec![
                            "fallback".to_owned().into(),
                            gpui::Image::from_bytes(gpui::ImageFormat::Tiff, tiff).into(),
                        ],
                    },
                    w,
                    cx,
                );
                assert!(e.marked_text_range(w, cx).is_none());
            })?;
            let draft = editor.update(app, |e, _, _| e.display_text().into_owned())?;
            let path = pasted_path(&draft);
            assert!(path.ends_with(".png"));
            let bytes = fs::read(file.parent().unwrap().join(path))?;
            assert_eq!(image::guess_format(&bytes)?, image::ImageFormat::Png);
            assert_eq!(
                image::load_from_memory(&bytes)?.into_rgba8().as_raw(),
                &[0x30, 0x20, 0x10, 0x80].repeat(2)
            );
            press(app, editor, "cmd-z")?;
            editor.update(app, |e, _, _| assert_eq!(e.display_text(), "selected"))?;
            assert_eq!(fs::read_to_string(file)?, "selected");
            Ok(())
        })
    }

    #[test]
    fn rejected_or_text_only_paste_does_not_write_image_cache() -> gpui::Result<()> {
        with_note("", |app, editor, file| {
            let source = tempdir()?;
            let real_image = source.path().join("image.png");
            let image = image_bytes(image::ImageFormat::Png);
            fs::write(&real_image, &image)?;
            let broken = source.path().join("broken.png");
            fs::write(&broken, &image[..image.len() / 2])?;
            let wrong_format = source.path().join("wrong.jpg");
            fs::write(&wrong_format, &image)?;
            let link = source.path().join("link.png");
            std::os::unix::fs::symlink(&real_image, &link)?;
            let directory = source.path().join("directory.png");
            fs::create_dir(&directory)?;
            let oversized = source.path().join("oversized.png");
            fs::File::create(&oversized)?.set_len(32 * 1024 * 1024 + 1)?;
            let cache = file.parent().unwrap().join(".cache");
            editor.update(app, |e, w, cx| {
                for path in [&broken, &wrong_format, &link, &directory, &oversized] {
                    e.set_selected_text_range(0..usize::MAX, w, cx);
                    e.paste(
                        ClipboardItem {
                            entries: vec![file_entry(path), "fallback".to_owned().into()],
                        },
                        w,
                        cx,
                    );
                    assert_eq!(e.display_text(), "fallback");
                    assert!(!cache.exists(), "{path:?}");
                }
                e.set_selected_text_range(0..usize::MAX, w, cx);
                let text = real_image.display().to_string();
                e.paste(ClipboardItem::new_string(text.clone()), w, cx);
                assert_eq!(e.display_text(), text);
                e.set_vim(true, cx);
                e.paste(
                    ClipboardItem {
                        entries: vec![file_entry(&real_image)],
                    },
                    w,
                    cx,
                );
                assert_eq!(e.display_text(), text);
                assert!(!cache.exists());
            })?;
            Ok(())
        })
    }

    #[test]
    fn vim_edits_are_draft_commands_and_respect_folded_headers() -> gpui::Result<()> {
        let header = "---\r\nname: Original\r\n---\r\n";
        let body = "one two three\r\nfour five\r\n🙂 e\u{301}x";
        let source = format!("{header}{body}");
        with_note(&source, |app, editor, file| {
            editor.update(app, |editor, _, cx| editor.set_vim(true, cx))?;
            let run = |app: &mut HeadlessAppContext,
                       keys: &'static str,
                       expected: &str|
             -> gpui::Result<()> {
                for key in keys.split_whitespace() {
                    press(app, editor, key)?;
                }
                editor.update(app, |e, _, _| {
                    assert_eq!(e.display_text(), format!("{header}{expected}"), "{keys}");
                })?;
                assert_eq!(fs::read_to_string(file)?, source);
                Ok(())
            };
            run(app, "2 d w", "three\r\nfour five\r\n🙂 e\u{301}x")?;
            run(app, "u", body)?;
            run(app, "shift-g x", "one two three\r\nfour five\r\n e\u{301}x")?;
            run(
                app,
                "u g g v i w d",
                " two three\r\nfour five\r\n🙂 e\u{301}x",
            )?;
            run(
                app,
                "u g g y y p",
                "one two three\r\none two three\r\nfour five\r\n🙂 e\u{301}x",
            )?;
            run(
                app,
                "u g g c i w",
                " two three\r\nfour five\r\n🙂 e\u{301}x",
            )?;
            editor.update(app, |e, w, cx| {
                e.replace_text_in_range(None, "changed", w, cx)
            })?;
            run(
                app,
                "escape w .",
                "changed changed three\r\nfour five\r\n🙂 e\u{301}x",
            )?;
            run(app, "u", "changed two three\r\nfour five\r\n🙂 e\u{301}x")?;
            run(
                app,
                "/ f i v e enter",
                "changed two three\r\nfour five\r\n🙂 e\u{301}x",
            )?;
            editor.update(app, |e, _, _| {
                assert!(e.display_text()[e.display_selection().head..].starts_with("five"))
            })?;
            for key in [":", "w", "enter"] {
                press(app, editor, key)?;
            }
            assert_eq!(
                fs::read_to_string(file)?,
                source.replacen("one", "changed", 1)
            );
            Ok(())
        })
    }

    #[test]
    fn vim_normal_moves_through_folded_header_display_rows() -> gpui::Result<()> {
        let header = "---\r\ne\u{301}: value\r\n---";
        let yaml = header.find('e').unwrap();
        let closing_fence = header.rfind("---").unwrap();
        for source in [header.to_owned(), format!("{header}\r\nbody\r\nsecond")] {
            let body = source.find("body").unwrap_or(source.len());
            with_note(&source, |app, editor, file| {
                editor.update(app, |e, _, cx| e.set_vim(true, cx))?;
                app.update_window(editor.into(), |_, window, cx| window.draw(cx).clear(cx))?;
                for (keys, expected) in [
                    ("k", closing_fence),
                    ("k", yaml),
                    ("l", yaml + "e\u{301}".len()),
                    ("h", yaml),
                    ("j", closing_fence),
                    ("j", body),
                    ("2 k", yaml),
                    ("2 j", body),
                ] {
                    for key in keys.split_whitespace() {
                        press(app, editor, key)?;
                    }
                    editor.update(app, |e, _, _| {
                        assert_eq!(e.display_selection(), Selection::caret(expected), "{keys}");
                        assert_eq!(e.display_text(), source);
                        assert!(!e.is_dirty());
                    })?;
                }
                assert_eq!(fs::read_to_string(file)?, source);
                Ok(())
            })?;
        }
        Ok(())
    }

    #[test]
    fn vim_horizontal_noop_on_empty_body_clears_the_vertical_column() -> gpui::Result<()> {
        let header = "---\r\nname: Note\r\n---";
        let yaml = header.find("name").unwrap();
        with_note(header, |app, editor, _| {
            editor.update(app, |e, _, cx| e.set_vim(true, cx))?;
            app.update_window(editor.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            for (keys, expected) in [
                ("2 k l", yaml + 1),
                ("2 j", header.len()),
                ("h", header.len()),
                ("2 k", yaml),
                (": 4 enter", header.len()),
            ] {
                for key in keys.split_whitespace() {
                    press(app, editor, key)?;
                }
                editor.update(app, |e, _, _| {
                    assert_eq!(e.display_selection(), Selection::caret(expected), "{keys}");
                    assert_eq!(e.display_text(), header);
                })?;
            }
            Ok(())
        })
    }

    #[test]
    fn vim_operator_boundaries_leave_unreachable_lines_and_hidden_yaml_alone() -> gpui::Result<()> {
        let header = "---\r\nname: N\r\n---";
        let source = "---\r\nname: N\r\n---\r\none\r\ntwo";
        for (source, keys, expected) in [
            (header, "shift-v d", header),
            (header, "shift-p", "---\r\nname: N\r\n---\r\npaste\r\n"),
            (source, "g g d k", source),
            (source, "shift-v k d", "---\r\nname: N\r\n---\r\ntwo"),
            ("one\ntwo", "d k", "one\ntwo"),
            ("one\ntwo", "shift-g d j", "one\ntwo"),
            ("a bc def", "2 c w", " def"),
            ("a x b x c", "f b d shift-f x", "a b x c"),
        ] {
            with_note(source, |app, editor, _| {
                editor.update(app, |e, _, cx| {
                    e.set_vim(true, cx);
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string("paste\r\n".into()));
                })?;
                for key in keys.split_whitespace() {
                    press(app, editor, key)?;
                }
                editor.update(app, |e, _, _| {
                    assert_eq!(e.display_text(), expected, "{keys}")
                })?;
                Ok(())
            })?;
        }
        Ok(())
    }

    #[test]
    fn vim_modes_isolate_native_input_and_cancel_stale_commands() -> gpui::Result<()> {
        let source = "alpha β🙂\r\nend";
        with_note(source, |app, editor, file| {
            editor.update(app, |e, w, cx| {
                e.set_vim(true, cx);
                assert!(!e.accepts_text_input(w, cx));
                e.replace_text_in_range(None, "never", w, cx);
                e.replace_and_mark_text_in_range(None, "仮", None, w, cx);
                assert!(e.marked_text_range(w, cx).is_none());
                assert!(!e.is_dirty());
            })?;
            app.update_window(editor.into(), |_, w, _| w.activate_window())?;
            app.run_until_parked();
            press(app, editor, "d")?;
            app.update_window(editor.into(), |_, w, cx| {
                w.blur(cx);
                w.draw(cx).clear(cx);
            })?;
            editor.update(app, |e, w, cx| w.focus(&e.focus, cx))?;
            press(app, editor, "w")?;
            editor.update(app, |e, _, _| assert_eq!(e.display_text(), source))?;
            for key in ["shift-g", "v", "shift-g", "cmd-x", "h", "u"] {
                press(app, editor, key)?;
            }
            editor.update(app, |e, _, _| {
                assert_eq!(e.display_text(), source);
                assert_eq!(e.vim_status().as_deref(), Some("NORMAL"));
            })?;
            for key in ["g", "g", "i"] {
                press(app, editor, key)?;
            }
            editor.update(app, |e, w, cx| {
                assert!(e.accepts_text_input(w, cx));
                e.replace_and_mark_text_in_range(None, "あ", Some(1..1), w, cx);
            })?;
            press(app, editor, "escape")?;
            editor.update(app, |e, w, cx| {
                assert_eq!(e.display_text(), source);
                assert_eq!(e.vim_status().as_deref(), Some("INSERT"));
                e.replace_text_in_range(None, "初", w, cx);
            })?;
            press(app, editor, "escape")?;
            press(app, editor, "u")?;
            editor.update(app, |e, w, cx| {
                assert_eq!(e.display_text(), source);
                e.set_vim(false, cx);
                assert!(e.accepts_text_input(w, cx));
                e.replace_text_in_range(None, "typing", w, cx);
                assert!(e.display_text().starts_with("typing"));
            })?;
            assert_eq!(fs::read_to_string(file)?, source);
            Ok(())
        })
    }

    #[test]
    fn vim_table_navigation_is_nonediting_until_an_edge_then_single_undo() -> gpui::Result<()> {
        let source = "| A | B |\r\n| --- | --- |\r\n| one | two |";
        with_note(source, |app, editor, file| {
            editor.update(app, |e, _, cx| e.set_vim(true, cx))?;
            for key in ["ctrl-l", "ctrl-j"] {
                press(app, editor, key)?;
            }
            editor.update(app, |e, _, _| {
                assert_eq!(e.display_text(), source);
                assert_eq!(e.display_selection().head, source.find("two").unwrap());
                assert!(!e.is_dirty());
            })?;
            press(app, editor, "ctrl-l")?;
            editor.update(app, |e, _, _| {
                assert!(
                    e.display_text()
                        .lines()
                        .all(|line| line.matches('|').count() == 4)
                )
            })?;
            press(app, editor, "u")?;
            editor.update(app, |e, _, _| assert_eq!(e.display_text(), source))?;
            assert_eq!(fs::read_to_string(file)?, source);
            Ok(())
        })
    }

    #[test]
    fn table_typing_formats_only_the_edited_table_and_undo_groups_typing() -> gpui::Result<()> {
        let original = "Before\n\n|A|B|\n|---|---|\n|x|y|\n\n|C|D|\n|---|---|\n|u|v|";
        with_note(original, |app, editor, file| {
            editor.update(app, |editor, window, cx| {
                let caret = original.find("x|").unwrap() + 1;
                assert_eq!(editor.display_text(), original);
                editor.set_selected_text_range(caret..caret, window, cx);
                assert!(!editor.is_dirty());
                let untouched = original.find("|C").unwrap();
                for (elapsed, key) in " two words".chars().enumerate() {
                    let mut bytes = [0; 4];
                    let caret = editor.display_selection().head;
                    editor
                        .replace(
                            caret..caret,
                            key.encode_utf8(&mut bytes),
                            EditKind::Typing(Duration::from_millis(elapsed as u64 * 20)),
                        )
                        .unwrap();
                }
                let edited = editor.display_text();
                assert!(edited.contains("| x two words | y"));
                assert!(edited.ends_with(&original[untouched..]));
                assert_eq!(
                    editor.display_selection().head,
                    edited.find(" words").unwrap() + " words".len()
                );
            })?;
            assert_eq!(fs::read_to_string(file)?, original);
            press(app, editor, "cmd-z")?;
            editor.update(app, |editor, _, _| {
                assert_eq!(editor.display_text(), original)
            })?;
            press(app, editor, "cmd-shift-z")?;
            editor.update(app, |editor, _, _| {
                assert!(editor.display_text().contains("| x two words | y"))
            })
        })
    }

    #[test]
    fn table_enter_creates_and_grows_an_indented_crlf_table() -> gpui::Result<()> {
        let header = "  | Name | Qty |";
        let original = format!("Before\r\n\r\n{header}\r\n\r\nAfter");
        with_note(&original, |app, editor, _| {
            let header_end = original.find(header).unwrap() + header.len();
            editor.update(app, |editor, window, cx| {
                editor.set_selected_text_range(header_end..header_end, window, cx);
            })?;
            press(app, editor, "enter")?;
            editor.update(app, |editor, _, _| {
                let text = editor.display_text();
                let rows: Vec<_> = text.split("\r\n").collect();
                assert_eq!(rows.len(), 7);
                assert!(rows[3].starts_with("  |"));
                assert_eq!(text.as_bytes()[editor.display_selection().head - 2], b'|');
            })?;
            press(app, editor, "tab")?;
            press(app, editor, "enter")?;
            editor.update(app, |editor, _, _| {
                let text = editor.display_text();
                let rows: Vec<_> = text.split("\r\n").collect();
                assert_eq!(rows.len(), 8);
                assert_eq!(rows[4], rows[5]);
                let head = editor.display_selection().head;
                let row_start = text[..head].rfind("\r\n").unwrap() + 2;
                assert_eq!(text[row_start..head].matches('|').count(), 2);
            })?;
            press(app, editor, "cmd-enter")?;
            editor.update(app, |editor, _, _| {
                let text = editor.display_text();
                assert_eq!(editor.display_selection().head, text.find("After").unwrap());
            })
        })
    }

    #[test]
    fn table_shift_enter_inserts_to_the_right_in_one_step() -> gpui::Result<()> {
        let original = "Before\r\n\r\n  |A|B|\r\n  |:-|-:|\r\n  |猫|2|\r\n  |x|3|\r\n\r\nAfter";
        let expected = "Before\r\n\r\n  | A   |     | B   |\r\n  | :-- | --- | --: |\r\n  | 猫  |     | 2   |\r\n  | x   |     | 3   |\r\n\r\nAfter";
        with_note(original, |app, editor, file| {
            let before = original.find('猫').unwrap();
            let after = expected.find("|     | 2").unwrap() + 2;
            editor.update(app, |e, w, cx| {
                e.set_selected_text_range(before..before, w, cx)
            })?;
            press(app, editor, "shift-enter")?;
            editor.update(app, |e, _, _| {
                assert_eq!(e.display_text(), expected);
                assert_eq!(e.display_selection().head, after);
            })?;
            press(app, editor, "cmd-z")?;
            editor.update(app, |e, _, _| {
                assert_eq!(e.display_text(), original);
                assert_eq!(e.display_selection().head, before);
                assert!(!e.is_dirty());
            })?;
            press(app, editor, "cmd-shift-z")?;
            press(app, editor, "q")?;
            editor.update(app, |e, _, _| {
                assert!(e.display_text().contains("| 猫  | q   | 2   |"))
            })?;
            assert_eq!(fs::read_to_string(file)?, original);
            Ok(())
        })
    }

    #[test]
    fn table_shift_enter_appends_after_the_last_header_without_outer_pipes() -> gpui::Result<()> {
        with_note("A | B\n- | -\nx | y", |app, editor, _| {
            editor.update(app, |e, w, cx| e.set_selected_text_range(5..5, w, cx))?;
            press(app, editor, "shift-enter")?;
            press(app, editor, "c")?;
            editor.update(app, |e, _, _| {
                assert_eq!(
                    e.display_text(),
                    "| A   | B   | c   |\n| --- | --- | --- |\n| x   | y   |     |"
                );
            })
        })
    }

    #[test]
    fn table_exit_leaves_a_blank_separator_without_formatting() -> gpui::Result<()> {
        for newline in ["\n", "\r\n"] {
            let table = ["|A|B|", "|---|---|", "|x|y|"].join(newline);
            for (suffix, separator, tail) in [
                (String::new(), newline.repeat(2), ""),
                (newline.to_owned(), newline.repeat(2), ""),
                (format!("{newline}After"), newline.repeat(2), "After"),
                (newline.repeat(2), newline.repeat(2), ""),
                (
                    format!("{newline}  {newline}After"),
                    format!("{newline}  {newline}"),
                    "After",
                ),
            ] {
                let original = format!("{table}{suffix}");
                with_note(&original, |app, editor, _| {
                    press(app, editor, "cmd-enter")?;
                    editor.update(app, |editor, window, cx| {
                        assert_eq!(editor.display_text(), format!("{table}{separator}{tail}"));
                        assert_eq!(
                            editor.display_selection().head,
                            table.len() + separator.len()
                        );
                        editor.replace_text_in_range(None, "a|b", window, cx);
                        assert_eq!(
                            editor.display_text(),
                            format!("{table}{separator}a|b{tail}")
                        );
                    })
                })?;
            }
        }
        Ok(())
    }

    #[test]
    fn table_pointer_target_moves_with_padding_when_committing_ime() -> gpui::Result<()> {
        let original = "|A|B|\n|---|---|\n|x|y|\n\nParagraph below";
        with_note(original, |app, editor, _| {
            editor.update(app, |editor, window, cx| {
                let caret = original.find("x|").unwrap() + 1;
                editor.set_selected_text_range(caret..caret, window, cx);
                editor.replace_and_mark_text_in_range(None, "雪", None, window, cx);
                let target = editor.display_text().find("below").unwrap();
                editor.move_caret(target, false, false, cx);
                let text = editor.display_text();
                assert!(text.starts_with("| A"));
                assert_eq!(editor.marked_range(), None);
                assert_eq!(
                    editor.display_selection(),
                    Selection::caret(text.find("below").unwrap())
                );
            })
        })
    }

    #[test]
    fn table_enter_replaces_selection_but_tab_still_navigates() -> gpui::Result<()> {
        let original = "|A|B|\n|---|---|\n|word|y|";
        with_note(original, |app, editor, _| {
            let start = original.find("word").unwrap();
            editor.update(app, |editor, window, cx| {
                editor.set_selected_text_range(start..start + "word".len(), window, cx);
            })?;
            press(app, editor, "tab")?;
            editor.update(app, |editor, window, cx| {
                assert_eq!(editor.display_text(), original);
                assert_eq!(
                    editor.display_selection(),
                    Selection::caret(original.find('y').unwrap())
                );
                editor.set_selected_text_range(start..start + "word".len(), window, cx);
            })?;
            press(app, editor, "enter")?;
            editor.update(app, |editor, _, _| {
                assert_eq!(editor.display_text(), original.replace("word", "\n"));
                assert_eq!(editor.display_selection(), Selection::caret(start + 1));
            })
        })
    }

    #[test]
    fn table_formatting_ignores_edits_in_prose_before_and_after() -> gpui::Result<()> {
        let original = "Before\n\n|A|B|\n|---|---|\n|x|y|\nAfter";
        with_note(original, |app, editor, _| {
            editor.update(app, |editor, window, cx| {
                let before = original.find('\n').unwrap();
                editor.set_selected_text_range(before..before, window, cx);
                editor.replace_text_in_range(None, "!", window, cx);
                let after = editor.display_text().find("After").unwrap();
                editor.set_selected_text_range(after..after, window, cx);
                editor.replace_text_in_range(None, "New ", window, cx);
                assert_eq!(
                    editor.display_text(),
                    "Before!\n\n|A|B|\n|---|---|\n|x|y|\nNew After"
                );
            })
        })
    }

    #[test]
    fn table_delete_of_final_row_formats_the_rest_in_one_step() -> gpui::Result<()> {
        let original = "|A|B|\n|---|---|\n|x|y|\n|last|row|\n\nAfter";
        with_note(original, |app, editor, _| {
            editor.update(app, |editor, window, cx| {
                let row = original.find("|last").unwrap();
                editor.set_selected_text_range(row..row + "|last|row|\n".len(), window, cx);
            })?;
            press(app, editor, "delete")?;
            editor.update(app, |editor, _, _| {
                let text = editor.display_text();
                assert!(text.starts_with("| A   | B"));
                assert!(text.ends_with("\n\nAfter"));
                assert_eq!(
                    editor.display_selection().head,
                    text.len() - "\nAfter".len()
                );
            })?;
            press(app, editor, "cmd-z")?;
            editor.update(app, |editor, _, _| {
                assert_eq!(editor.display_text(), original)
            })
        })
    }

    #[test]
    fn table_native_typing_and_ime_commit_keep_spaces_and_selection() -> gpui::Result<()> {
        let original = "| Key | Qty |\n| --- | --- |\n| cup | 1   |";
        with_note(original, |app, editor, _| {
            editor.update(app, |editor, window, cx| {
                let at = original.find("cup").unwrap() + "cup".len();
                editor.set_selected_text_range(at..at, window, cx);
                editor.replace_text_in_range(None, " ", window, cx);
                let committed = editor.display_text().into_owned();
                assert!(committed[..editor.display_selection().head].ends_with("cup "));
                editor.replace_and_mark_text_in_range(None, "雪色", Some(0..1), window, cx);
                assert!(editor.display_text().contains("cup 雪色"));
                editor.unmark_text(window, cx);
                let text = editor.display_text();
                let selection = editor.display_selection();
                assert_eq!(&text[selection.anchor..selection.head], "雪");
                assert!(text.contains("| cup 雪色 |"));
                assert_eq!(editor.marked_range(), None);
            })?;
            press(app, editor, "cmd-z")?;
            editor.update(app, |editor, _, _| {
                assert!(!editor.display_text().contains("雪色"));
                assert!(editor.display_text()[..editor.display_selection().head].ends_with("cup "));
            })
        })
    }

    #[test]
    fn repeated_outdent_keeps_the_line_whose_indent_clamped_the_selection() -> gpui::Result<()> {
        for reselect in [false, true] {
            with_note("        a\n        b", |app, editor, _| {
                editor.update(app, |editor, window, cx| {
                    editor.set_selected_text_range(1..12, window, cx);
                })?;
                press(app, editor, "shift-tab")?;
                editor.update(app, |editor, window, cx| {
                    assert_eq!(editor.display_text(), "    a\n    b");
                    let selection = editor.selected_text_range(false, window, cx).unwrap();
                    assert_eq!(selection.range, 0..6);
                    if reselect {
                        editor.set_selected_text_range(selection.range, window, cx);
                    }
                })?;
                press(app, editor, "shift-tab")?;
                editor.update(app, |editor, window, cx| {
                    assert_eq!(
                        editor.display_text(),
                        if reselect { "a\n    b" } else { "a\nb" }
                    );
                    assert_eq!(
                        editor.selected_text_range(false, window, cx).unwrap().range,
                        0..2
                    );
                })
            })?;
        }
        Ok(())
    }

    #[test]
    fn noop_outdent_breaks_typing_without_adding_undo() -> gpui::Result<()> {
        with_note("", |app, editor, _| {
            editor.update(app, |editor, _, _| {
                editor
                    .replace(0..0, "a", EditKind::Typing(std::time::Duration::ZERO))
                    .unwrap();
            })?;
            press(app, editor, "shift-tab")?;
            editor.update(app, |editor, _, _| {
                assert_eq!(editor.display_text(), "a");
                editor
                    .replace(
                        1..1,
                        "b",
                        EditKind::Typing(std::time::Duration::from_millis(1)),
                    )
                    .unwrap();
            })?;
            press(app, editor, "cmd-z")?;
            editor.update(app, |editor, _, _| assert_eq!(editor.display_text(), "a"))?;
            press(app, editor, "cmd-z")?;
            editor.update(app, |editor, _, _| assert_eq!(editor.display_text(), ""))
        })
    }

    #[test]
    fn tab_and_undo_keep_the_unterminated_header_folded() -> gpui::Result<()> {
        for (header, separator) in [
            ("---\nname: A\n---", "\n"),
            ("---\r\nname: A\r\n---", "\r\n"),
            ("---\r\nname: A\r\n---\r", "\n"),
        ] {
            with_note(header, |app, editor, _| {
                press(app, editor, "tab")?;
                editor.update(app, |editor, _, _| {
                    assert_eq!(editor.display_text(), format!("{header}{separator}\t"));
                    assert_eq!(
                        editor.edit_start(&editor.display_text()),
                        header.len() + separator.len()
                    );
                })?;
                press(app, editor, "cmd-z")?;
                editor.update(app, |editor, _, _| {
                    assert_eq!(editor.display_text(), header);
                    assert_eq!(editor.edit_start(header), header.len());
                })?;
                press(app, editor, "cmd-shift-z")?;
                editor.update(app, |editor, _, _| {
                    assert_eq!(editor.display_text(), format!("{header}{separator}\t"));
                    assert_eq!(
                        editor.edit_start(&editor.display_text()),
                        header.len() + separator.len()
                    );
                })
            })?;
        }
        Ok(())
    }

    #[test]
    fn native_preedit_commits_once_without_changing_folded_yaml() -> gpui::Result<()> {
        let header = "---\nname: Example\n---";
        with_note(header, |app, editor, file| {
            let expected = format!("{header}\n候🙂");
            editor.update(app, |editor, window, cx| {
                editor.replace_and_mark_text_in_range(None, "仮", None, window, cx);
                assert_eq!(editor.display_text(), format!("{header}\n仮"));
                assert!(editor.is_dirty());
                editor.replace_and_mark_text_in_range(None, "", None, window, cx);
                assert_eq!(editor.display_text(), header);
                assert!(!editor.is_dirty());

                editor.replace_and_mark_text_in_range(None, "候", None, window, cx);
                editor.replace_and_mark_text_in_range(None, "候🙂", Some(1..3), window, cx);
                let selection = editor.selected_text_range(false, window, cx).unwrap();
                assert_eq!(selection.range, header.len() + 2..header.len() + 4);
                editor.unmark_text(window, cx);
                editor.unmark_text(window, cx);
                assert_eq!(editor.marked_range(), None);
                assert_eq!(editor.display_text(), expected);
            })?;
            assert_eq!(fs::read_to_string(file)?, header);
            press(app, editor, "cmd-z")?;
            editor.update(app, |editor, _, _| {
                assert_eq!(editor.display_text(), header)
            })?;
            press(app, editor, "cmd-shift-z")?;
            editor.update(app, |editor, _, _| {
                assert_eq!(editor.display_text(), expected)
            })
        })
    }

    #[test]
    fn appkit_updates_anchor_to_the_mark_and_insert_text_commits_it() -> gpui::Result<()> {
        with_note("ab🙂", |app, editor, _| {
            editor.update(app, |editor, window, cx| {
                editor.replace_and_mark_text_in_range(Some(4..4), "x🙂", None, window, cx);
                editor.replace_and_mark_text_in_range(Some(0..1), "y", None, window, cx);
                assert_eq!(editor.display_text(), "ab🙂y🙂");
                let range = editor.marked_text_range(window, cx).unwrap();
                assert_eq!(range, 4..5);
                editor.replace_text_in_range(Some(0..0), "z", window, cx);
                assert_eq!(editor.display_text(), "ab🙂z🙂");
                assert!(editor.marked_range().is_none());
            })?;
            press(app, editor, "cmd-z")?;
            editor.update(app, |editor, window, cx| {
                assert_eq!(editor.display_text(), "ab🙂");
                editor.replace_text_in_range(Some(1..2), "!", window, cx);
                assert_eq!(editor.display_text(), "a!🙂");
            })
        })
    }

    #[test]
    fn return_commits_the_selected_preedit_and_continues_after_it() -> gpui::Result<()> {
        with_note("- tail", |app, editor, _| {
            editor.update(app, |editor, window, cx| {
                editor.set_selected_text_range(2..2, window, cx);
                editor.replace_and_mark_text_in_range(None, "候補", Some(0..2), window, cx);
                assert_eq!(
                    editor.selected_text_range(false, window, cx).unwrap().range,
                    2..4
                );
            })?;
            press(app, editor, "enter")?;
            editor.update(app, |editor, window, cx| {
                assert_eq!(editor.display_text(), "- 候補\n- tail");
                assert!(editor.marked_range().is_none());
                assert_eq!(
                    editor.selected_text_range(false, window, cx).unwrap().range,
                    7..7
                );
            })?;
            press(app, editor, "cmd-z")?;
            editor.update(app, |editor, window, cx| {
                assert_eq!(editor.display_text(), "- 候補tail");
                assert_eq!(
                    editor.selected_text_range(false, window, cx).unwrap().range,
                    4..4
                );
            })
        })
    }

    #[test]
    fn redo_leaves_preedit_active() -> gpui::Result<()> {
        with_note("", |app, editor, _| {
            editor.update(app, |editor, window, cx| {
                editor.replace_and_mark_text_in_range(None, "仮", None, window, cx);
            })?;
            press(app, editor, "cmd-shift-z")?;
            editor.update(app, |editor, _, _| {
                assert_eq!(editor.display_text(), "仮");
                assert_eq!(editor.marked_range(), Some(0.."仮".len()));
            })
        })
    }

    #[test]
    fn compact_label_enters_real_bytes_and_blur_refolds_a_short_header() -> gpui::Result<()> {
        let header = "---\r\n...";
        with_note(header, |app, editor, file| {
            app.update_window(editor.into(), |_, window, cx| {
                window.activate_window();
                cx.set_reduce_motion(true);
            })?;
            app.run_until_parked();
            let draw = |app: &mut HeadlessAppContext| -> gpui::Result<Bounds<Pixels>> {
                app.update_window(editor.into(), |_, window, cx| window.draw(cx).clear(cx))?;
                editor.update(app, |editor, window, cx| {
                    editor
                        .bounds_for_range(header.len()..header.len(), window.bounds(), window, cx)
                        .unwrap()
                })
            };
            let folded = draw(app)?;
            let byte = 5;
            for x in [1., 60.] {
                let pos = point(
                    folded.left() + px(x),
                    folded.center().y - folded.size.height,
                );
                app.update_window(editor.into(), |_, window, cx| {
                    window.dispatch_event(
                        PlatformInput::MouseDown(MouseDownEvent {
                            button: MouseButton::Left,
                            position: pos,
                            click_count: 1,
                            ..Default::default()
                        }),
                        cx,
                    );
                })?;
                app.update_window(editor.into(), |_, window, cx| {
                    window.dispatch_event(
                        PlatformInput::MouseMove(MouseMoveEvent {
                            position: pos + point(px(0.), px(1.)),
                            pressed_button: Some(MouseButton::Left),
                            ..Default::default()
                        }),
                        cx,
                    );
                    window.dispatch_event(
                        PlatformInput::MouseUp(MouseUpEvent {
                            button: MouseButton::Left,
                            position: pos,
                            ..Default::default()
                        }),
                        cx,
                    );
                })?;
                assert_eq!(draw(app)?.top(), folded.top() + folded.size.height);
                editor.update(app, |editor, window, cx| {
                    assert_eq!(
                        editor.selected_text_range(false, window, cx).unwrap().range,
                        byte..byte
                    );
                    assert!(
                        editor
                            .bounds_for_range(byte..byte, window.bounds(), window, cx)
                            .is_some()
                    );
                    window.blur(cx);
                    assert!(!editor.is_dirty());
                })?;
                assert_eq!(draw(app)?, folded);
                editor.update(app, |editor, window, cx| {
                    assert!(
                        editor
                            .bounds_for_range(byte..byte, window.bounds(), window, cx)
                            .is_none()
                    );
                    assert_eq!(
                        editor.selected_text_range(false, window, cx).unwrap().range,
                        byte..byte
                    );
                })?;
            }
            assert_eq!(fs::read_to_string(file)?, header);
            Ok(())
        })
    }

    #[test]
    fn closing_fence_eof_stays_raw_for_line_end_typing_and_backspace() -> gpui::Result<()> {
        for header in ["---\ntags: []\n---", "---\ntags: []\n--"] {
            with_note(header, |app, editor, _| {
                let complete = "---\ntags: []\n---";
                editor.update(app, |editor, window, cx| {
                    editor.set_selected_text_range(header.len() - 1..header.len() - 1, window, cx);
                })?;
                press(app, editor, "cmd-right")?;
                editor.update(app, |editor, window, cx| {
                    if header != complete {
                        editor.replace_text_in_range(None, "-", window, cx);
                    }
                    assert_eq!(editor.display_text(), complete);
                    assert_eq!(
                        editor.text_input_editable_range(window, cx),
                        Some(0..complete.len())
                    );
                    editor.replace_text_in_range(None, "-", window, cx);
                    assert_eq!(editor.display_text(), format!("{complete}-"));
                })?;
                press(app, editor, "backspace")?;
                editor.update(app, |editor, window, cx| {
                    assert_eq!(editor.display_text(), complete);
                    editor.replace_and_mark_text_in_range(None, "-", None, window, cx);
                    assert_eq!(editor.display_text(), format!("{complete}-"));
                    editor.replace_and_mark_text_in_range(None, "", None, window, cx);
                })?;
                press(app, editor, "backspace")?;
                editor.update(app, |editor, _, _| {
                    assert_eq!(editor.display_text(), &complete[..complete.len() - 1]);
                })
            })?;
        }
        Ok(())
    }

    #[test]
    fn empty_native_commit_discards_only_the_folded_body_preedit_separator() -> gpui::Result<()> {
        for (header, sep) in [("---\ntags: []\n---", "\n"), ("---\r\n...", "\r\n")] {
            with_note(header, |app, editor, file| {
                editor.update(app, |editor, window, cx| {
                    editor.replace_and_mark_text_in_range(None, "仮", None, window, cx);
                    assert_eq!(editor.display_text(), format!("{header}{sep}仮"));
                    editor.replace_text_in_range(None, "", window, cx);
                    assert_eq!(editor.display_text(), header);
                    assert_eq!(editor.marked_range(), None);
                    assert!(!editor.is_dirty());
                })?;
                press(app, editor, "cmd-z")?;
                press(app, editor, "cmd-shift-z")?;
                editor.update(app, |editor, _, _| {
                    assert_eq!(editor.display_text(), header)
                })?;
                assert_eq!(fs::read_to_string(file)?, header);
                Ok(())
            })?;
        }
        Ok(())
    }

    #[test]
    fn header_reversal_keeps_body_and_caret_hit_geometry_in_sync() -> gpui::Result<()> {
        let header = format!("---\n{}---\n", "name: item\n".repeat(8));
        let original = format!("{header}body");
        with_note(&original, |app, editor, _| {
            app.update_window(editor.into(), |_, window, _| window.activate_window())?;
            app.run_until_parked();
            let draw = |app: &mut HeadlessAppContext, ms| -> gpui::Result<Bounds<Pixels>> {
                app.advance_clock(Duration::from_millis(ms));
                app.update_window(editor.into(), |_, window, cx| window.draw(cx).clear(cx))?;
                editor.update(app, |editor, window, cx| {
                    let bounds = window.bounds();
                    let body = editor
                        .bounds_for_range(header.len()..header.len(), bounds, window, cx)
                        .unwrap();
                    let caret = editor.display_selection().head;
                    let caret_bounds = editor
                        .bounds_for_range(caret..caret, bounds, window, cx)
                        .unwrap();
                    assert_eq!(
                        editor.character_index_for_point(
                            point(caret_bounds.left(), caret_bounds.center().y),
                            window,
                            cx
                        ),
                        Some(caret)
                    );
                    body
                })
            };
            let folded = draw(app, 0)?;
            press(app, editor, "up")?;
            assert_eq!(draw(app, 0)?, folded);
            let mid = draw(app, 60)?;
            assert!(mid.top() > folded.top());
            press(app, editor, "down")?;
            assert_eq!(draw(app, 0)?, mid);
            let returning = draw(app, 60)?;
            assert!(folded.top() < returning.top() && returning.top() < mid.top());
            assert_eq!(draw(app, 200)?, folded);
            press(app, editor, "cmd-z")?;
            editor.update(app, |editor, _, _| assert!(!editor.is_dirty()))
        })
    }

    #[test]
    fn opening_a_long_header_scrolls_only_enough_for_the_caret() -> gpui::Result<()> {
        let header = format!("---\n{}---\n", "name: item\n".repeat(48));
        with_note(&format!("{header}body"), |app, editor, _| {
            app.update_window(editor.into(), |_, window, _| window.activate_window())?;
            app.run_until_parked();
            app.update_window(editor.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            press(app, editor, "up")?;
            for _ in 0..10 {
                app.advance_clock(Duration::from_millis(20));
                app.update_window(editor.into(), |_, window, cx| window.draw(cx).clear(cx))?;
                app.run_until_parked();
            }
            editor.update(app, |editor, window, cx| {
                let caret = editor.display_selection().head;
                assert_eq!(caret, header.len() - 4);
                let bounds = editor
                    .bounds_for_range(caret..caret, window.bounds(), window, cx)
                    .unwrap();
                assert_eq!(bounds.bottom(), window.bounds().bottom());
                assert!(editor.scroll.offset().y < px(0.));
                editor.scroll.set_offset(point(px(0.), px(0.)));
                window.refresh();
                assert!(!editor.is_dirty());
            })?;
            app.update_window(editor.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            editor.update(app, |editor, _, _| {
                assert_eq!(editor.scroll.offset().y, px(0.));
                assert!(!editor.is_dirty());
            })
        })
    }

    #[test]
    fn native_header_selection_and_undo_restore_the_editing_range() -> gpui::Result<()> {
        let header = "---\nname: A\n---\n";
        with_note(header, |app, editor, _| {
            editor.update(app, |editor, window, cx| {
                editor.set_selected_text_range(10..11, window, cx);
                assert_eq!(
                    editor.selected_text_range(false, window, cx).unwrap().range,
                    10..11
                );
                assert_eq!(
                    editor.text_input_editable_range(window, cx),
                    Some(0..header.len())
                );
                editor.replace_text_in_range(None, "B", window, cx);
                editor.set_selected_text_range(header.len()..header.len(), window, cx);
                assert_eq!(
                    editor.text_input_editable_range(window, cx),
                    Some(header.len()..header.len())
                );
            })?;
            press(app, editor, "cmd-z")?;
            editor.update(app, |editor, window, cx| {
                assert_eq!(editor.display_text(), header);
                assert!(!editor.is_dirty());
                assert_eq!(
                    editor.selected_text_range(false, window, cx).unwrap().range,
                    10..11
                );
            })?;
            press(app, editor, "cmd-shift-z")?;
            editor.update(app, |editor, window, cx| {
                assert_eq!(editor.display_text(), "---\nname: B\n---\n");
                assert_eq!(
                    editor.text_input_editable_range(window, cx),
                    Some(0..header.len())
                );
            })
        })
    }

    #[test]
    fn left_enters_crlf_header_but_backspace_and_select_all_protect_body_start() -> gpui::Result<()>
    {
        let header = "---\r\n---\r\n";
        let original = format!("{header}Body");
        with_note(&original, |app, editor, file| {
            press(app, editor, "backspace")?;
            press(app, editor, "left")?;
            editor.update(app, |editor, window, cx| {
                assert_eq!(
                    editor.selected_text_range(false, window, cx).unwrap().range,
                    header.len() - 2..header.len() - 2
                );
                assert!(!editor.is_dirty());
            })?;
            press(app, editor, "right")?;
            press(app, editor, "cmd-a")?;
            editor.update(app, |editor, window, cx| {
                assert_eq!(
                    editor.selected_text_range(false, window, cx).unwrap().range,
                    header.len()..original.len()
                );
                assert!(editor.save(cx));
            })?;
            press(app, editor, "cmd-z")?;
            assert_eq!(fs::read_to_string(file)?, original);
            editor.update(app, |editor, _, _| {
                assert_eq!(editor.display_text(), original)
            })
        })
    }

    #[test]
    fn paste_preserves_its_first_body_newline_even_without_a_fence_terminator() -> gpui::Result<()>
    {
        for (header, separator) in [
            ("---\nname: A\n---", "\n"),
            ("---\r\nname: A\r\n---", "\r\n"),
            ("---\r\nname: A\r\n---\r", "\n"),
        ] {
            with_note(header, |app, editor, _| {
                editor.update(app, |editor, window, cx| {
                    editor.paste(ClipboardItem::new_string("\nX".into()), window, cx);
                    assert_eq!(editor.display_text(), format!("{header}{separator}\nX"));
                })
            })?;
        }
        Ok(())
    }

    #[test]
    fn native_selection_and_edits_cannot_split_crlf() -> gpui::Result<()> {
        with_note("🙂\r\nB", |app, editor, _| {
            editor.update(app, |editor, window, cx| {
                editor.set_selected_text_range(3..3, window, cx);
                assert_eq!(
                    editor.selected_text_range(false, window, cx).unwrap().range,
                    2..2
                );
                editor.replace_text_in_range(Some(3..3), "x", window, cx);
                assert_eq!(editor.display_text(), "🙂x\r\nB");
                editor.replace_text_in_range(Some(3..4), "y", window, cx);
                assert_eq!(editor.display_text(), "🙂xyB");
            })
        })
    }

    #[test]
    fn switching_notes_restores_draft_selection_and_undo_without_saving() -> gpui::Result<()> {
        let header = "---\r\nname: A\r\n---\r\n";
        let original = format!("{header}Body");
        with_note(&original, |app, handle, file| {
            let other = file.with_file_name("other.md");
            let other_text = format!("{header}Other\r\n");
            fs::write(&other, &other_text)?;
            let draft = format!("{original}!");
            let after_edit = handle.update(app, |editor, window, cx| {
                let before = editor.revision();
                editor.set_selected_text_range(original.len()..original.len(), window, cx);
                assert_eq!(editor.revision(), before);
                editor.replace_text_in_range(
                    Some(header.len()..original.len()),
                    "Body",
                    window,
                    cx,
                );
                assert_eq!(editor.revision(), before);
                editor.replace_text_in_range(None, "!", window, cx);
                let after_edit = editor.revision();
                assert!(after_edit > before);
                editor.set_selected_text_range(0..0, window, cx);
                assert_eq!(editor.revision(), after_edit);
                after_edit
            })?;
            app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            let after_switches = handle.update(app, |editor, window, cx| {
                assert!(editor.geometry.matches_text(&draft));
                editor.scroll.set_offset(gpui::point(px(0.), px(-40.)));
                assert_eq!(editor.revision(), after_edit);
                let prior_focus = editor.focus.clone();
                assert!(editor.open_note(Path::new("other.md"), cx));
                assert_ne!(editor.focus, prior_focus);
                assert_eq!(editor.scroll.offset().y, px(0.));
                assert!(!editor.geometry.matches_text(&draft));
                assert!(!editor.is_dirty());
                assert!(editor.has_unsaved_changes());
                assert_eq!(editor.display_selection(), Selection::caret(header.len()));
                assert_eq!(editor.vault().current_path(), Some(Path::new("other.md")));
                assert!(editor.revision() > after_edit);
                editor.set_selected_text_range(0..0, window, cx);
                assert!(editor.open_note(Path::new("note.md"), cx));
                assert!(editor.open_note(Path::new("other.md"), cx));
                assert_eq!(editor.display_selection(), Selection::caret(0));
                assert!(editor.open_note(Path::new("note.md"), cx));
                assert_eq!(editor.display_text(), draft);
                assert_eq!(editor.display_selection(), Selection::caret(0));
                assert!(editor.is_dirty());
                window.focus(&editor.focus, cx);
                editor.revision()
            })?;
            assert_eq!(fs::read(file)?, original.as_bytes());
            assert_eq!(fs::read(other)?, other_text.as_bytes());
            press(app, handle, "cmd-z")?;
            let after_undo = handle.update(app, |editor, _, _| {
                assert_eq!(editor.display_text(), original);
                assert!(!editor.has_unsaved_changes());
                assert!(editor.revision() > after_switches);
                editor.revision()
            })?;
            press(app, handle, "cmd-z")?;
            handle.update(app, |editor, _, _| {
                assert_eq!(editor.revision(), after_undo)
            })?;
            press(app, handle, "cmd-shift-z")?;
            handle.update(app, |editor, _, _| {
                assert_eq!(editor.display_text(), draft);
                assert!(editor.revision() > after_undo);
            })?;
            assert_eq!(fs::read(file)?, original.as_bytes());
            Ok(())
        })
    }

    #[test]
    fn switching_commits_ime_and_a_failed_open_keeps_the_previous_note_usable() -> gpui::Result<()>
    {
        with_note("original", |app, handle, file| {
            let other = file.with_file_name("other.md");
            fs::write(&other, "Other")?;
            let before_open = handle.update(app, |editor, window, cx| {
                let before = editor.revision();
                let focus = editor.focus.clone();
                editor.replace_and_mark_text_in_range(Some(8..8), "仮", None, window, cx);
                assert!(editor.has_unsaved_changes());
                assert_eq!(editor.revision(), before);
                assert!(!editor.open_note(Path::new("missing.md"), cx));
                assert!(editor.status.as_deref().unwrap().contains("missing.md"));
                assert_eq!(editor.vault().current_path(), Some(Path::new("note.md")));
                assert_eq!(editor.focus, focus);
                assert_eq!(editor.display_text(), "original仮");
                assert_eq!(editor.vault().text(), Some("original仮"));
                assert!(editor.marked_range().is_none());
                assert!(editor.revision() > before);
                editor.revision()
            })?;
            handle.update(app, |editor, window, cx| {
                editor.replace_and_mark_text_in_range(None, "名", None, window, cx);
                assert!(editor.open_note(Path::new("other.md"), cx));
                assert!(editor.status.is_none());
                assert!(editor.marked_range().is_none());
                assert!(editor.open_note(Path::new("note.md"), cx));
                assert_eq!(editor.display_text(), "original仮名");
                assert!(editor.revision() > before_open);
                window.focus(&editor.focus, cx);
            })?;
            press(app, handle, "cmd-z")?;
            handle.update(app, |editor, _, _| {
                assert_eq!(editor.display_text(), "original仮")
            })?;
            press(app, handle, "cmd-z")?;
            handle.update(app, |editor, _, _| {
                assert_eq!(editor.display_text(), "original")
            })?;
            assert_eq!(fs::read(file)?, b"original");
            assert_eq!(fs::read(other)?, b"Other");
            Ok(())
        })
    }

    #[test]
    fn trash_requires_explicit_save_for_active_composition_and_restores_saved_text()
    -> gpui::Result<()> {
        let header = "---\nname: A\n---\n";
        let original = format!("{header}original");
        let edited = format!("{header}仮riginal");
        with_note(&original, |app, handle, file| {
            let path = Path::new("note.md");
            let target = handle.update(app, |editor, window, cx| {
                let before = editor.revision();
                let focus = editor.focus.clone();
                let mark = header.len()..header.len() + 1;
                editor.replace_and_mark_text_in_range(Some(mark.clone()), "o", None, window, cx);
                assert!(!editor.is_dirty());
                assert!(editor.trash_needs_save(path));
                let target = editor.vault().trash_target(path)?;
                assert!(editor.move_to_trash(&target, false, cx).is_err());
                assert_eq!(editor.marked_range(), Some(mark));
                assert_eq!(editor.vault().current_path(), Some(path));
                assert_eq!(editor.focus, focus);
                assert_eq!(editor.revision(), before);
                editor.replace_and_mark_text_in_range(None, "仮", None, window, cx);
                assert_eq!(editor.display_text(), edited);
                std::io::Result::Ok(target)
            })??;
            assert_eq!(fs::read_to_string(file)?, original);
            app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            handle.update(app, |editor, _, cx| -> std::io::Result<()> {
                let focus = editor.focus.clone();
                let before = editor.revision();
                assert!(editor.geometry.matches_text(&edited));
                editor.scroll.set_offset(gpui::point(px(0.), px(-40.)));
                editor.move_to_trash(&target, true, cx)?;
                assert!(!file.exists());
                assert_eq!(editor.vault().current_path(), None);
                assert_eq!(editor.marked_range(), None);
                assert_eq!(editor.display_selection(), Selection::default());
                assert_ne!(editor.focus, focus);
                assert_eq!(editor.scroll.offset().y, px(0.));
                assert!(!editor.geometry.matches_text(&edited));
                assert!(editor.revision() > before);

                let before = editor.revision();
                let entries = editor.vault().trash_entries()?;
                assert_eq!(entries.len(), 1);
                assert_eq!(editor.restore_from_trash(&entries[0], cx)?, path);
                assert_eq!(editor.vault().current_path(), None);
                assert!(editor.revision() > before);
                assert!(editor.open_note(path, cx));
                assert_eq!(editor.display_text(), edited);
                assert_eq!(editor.display_selection(), Selection::caret(header.len()));
                Ok(())
            })??;
            assert_eq!(fs::read_to_string(file)?, edited);
            Ok(())
        })
    }

    #[test]
    fn trash_and_restore_folder_preserve_unrelated_draft_history_and_composition()
    -> gpui::Result<()> {
        with_note("original", |app, handle, file| {
            let active = Path::new("note.md");
            let folder = Path::new("Drafts");
            let nested = folder.join("other.md");
            let root = file.parent().unwrap();
            fs::create_dir(root.join(folder))?;
            fs::write(root.join(&nested), "Other")?;
            handle.update(app, |editor, window, cx| -> std::io::Result<()> {
                assert!(editor.open_note(&nested, cx));
                editor.replace_text_in_range(Some(5..5), "?", window, cx);
                assert!(editor.open_note(active, cx));
                window.focus(&editor.focus, cx);
                editor.replace_text_in_range(Some(8..8), "!", window, cx);
                editor.set_selected_text_range(1..4, window, cx);
                editor.replace_and_mark_text_in_range(Some(9..9), "仮", None, window, cx);
                let selection = editor.display_selection();
                let marked = editor.marked_range();
                let focus = editor.focus.clone();
                editor.scroll.set_offset(gpui::point(px(0.), px(-40.)));

                assert!(editor.trash_needs_save(folder));
                assert!(!editor.trash_needs_save(Path::new("Draft")));
                let target = editor.vault().trash_target(folder)?;
                assert!(editor.move_to_trash(&target, false, cx).is_err());
                assert_eq!(fs::read_to_string(root.join(&nested))?, "Other");
                editor.move_to_trash(&target, true, cx)?;
                assert!(!root.join(folder).exists());
                let entries = editor.vault().trash_entries()?;
                assert_eq!(entries.len(), 1);
                assert_eq!(editor.restore_from_trash(&entries[0], cx)?, folder);
                assert_eq!(fs::read_to_string(root.join(&nested))?, "Other?");

                assert_eq!(editor.vault().current_path(), Some(active));
                assert_eq!(editor.vault().text(), Some("original!"));
                assert_eq!(editor.display_text(), "original!仮");
                assert_eq!(editor.display_selection(), selection);
                assert_eq!(editor.marked_range(), marked);
                assert_eq!(editor.focus, focus);
                assert_eq!(editor.scroll.offset().y, px(-40.));
                assert!(editor.is_dirty());
                Ok(())
            })??;
            press(app, handle, "escape")?;
            handle.update(app, |editor, _, _| {
                assert_eq!(editor.display_selection(), Selection { anchor: 1, head: 4 });
            })?;
            press(app, handle, "cmd-z")?;
            handle.update(app, |editor, _, _| {
                assert_eq!(editor.display_text(), "original");
                assert!(!editor.has_unsaved_changes());
            })?;
            assert_eq!(fs::read_to_string(file)?, "original");
            Ok(())
        })
    }

    #[test]
    fn single_file_trash_refuses_without_committing_composition() -> gpui::Result<()> {
        let root = tempdir()?;
        let path = Path::new("note.md");
        let file = root.path().join(path);
        fs::write(&file, "original")?;
        let other = Path::new("other.md");
        fs::write(root.path().join(other), "Other")?;
        let cache = tempdir()?;
        let mut directory_vault = Vault::with_cache(root.path(), cache.path())?;
        let target = directory_vault.trash_target(path)?;
        directory_vault.move_to_trash(other, false)?;
        let entry = directory_vault.trash_entries()?.pop().unwrap();
        let vault = Vault::open_file(&file)?;
        let mut app = HeadlessAppContext::new(Arc::new(NoopTextSystem));
        let handle = app.open_window(size(px(500.), px(300.)), |_, cx| {
            cx.new(|cx| Editor::new(vault, cx))
        })?;
        handle.update(&mut app, |editor, window, cx| {
            let before = editor.revision();
            editor.replace_and_mark_text_in_range(Some(8..8), "仮", None, window, cx);
            assert_eq!(
                editor.move_to_trash(&target, true, cx).unwrap_err().kind(),
                std::io::ErrorKind::Unsupported
            );
            assert_eq!(
                editor.restore_from_trash(&entry, cx).unwrap_err().kind(),
                std::io::ErrorKind::Unsupported
            );
            assert_eq!(editor.vault().text(), Some("original"));
            assert_eq!(editor.display_text(), "original仮");
            assert!(editor.marked_range().is_some());
            assert_eq!(editor.revision(), before);
        })?;
        assert_eq!(fs::read_to_string(file)?, "original");
        assert!(!root.path().join(other).exists());
        Ok(())
    }

    #[test]
    fn save_all_reports_inactive_conflicts_and_preserves_active_note_and_selection()
    -> gpui::Result<()> {
        with_note("original", |app, handle, file| {
            let other = file.with_file_name("other.md");
            fs::write(&other, "Other")?;
            handle.update(app, |editor, window, cx| {
                editor.replace_text_in_range(Some(8..8), "!", window, cx);
                assert!(editor.open_note(Path::new("other.md"), cx));
                window.focus(&editor.focus, cx);
                editor.replace_text_in_range(Some(5..5), "?", window, cx);
                editor.set_selected_text_range(1..4, window, cx);
            })?;
            let before_save = handle.update(app, |editor, _, _| editor.revision())?;
            press(app, handle, "cmd-s")?;
            handle.update(app, |editor, _, _| {
                assert!(editor.revision() > before_save);
                assert!(!editor.is_dirty());
                assert!(editor.has_unsaved_changes());
            })?;
            assert_eq!(fs::read(file)?, b"original");
            assert_eq!(fs::read(&other)?, b"Other?");

            fs::write(file, b"external\r\n")?;
            handle.update(app, |editor, _, cx| {
                let selection = editor.display_selection();
                let focus = editor.focus.clone();
                let before = editor.revision();
                assert!(!editor.save_all(cx));
                assert!(editor.revision() > before);
                assert!(editor.status.as_deref().unwrap().contains("note.md"));
                assert_eq!(editor.vault().current_path(), Some(Path::new("other.md")));
                assert_eq!(editor.display_selection(), selection);
                assert_eq!(editor.focus, focus);
                assert!(editor.has_unsaved_changes());
            })?;
            assert_eq!(fs::read(file)?, b"external\r\n");
            assert_eq!(fs::read(&other)?, b"Other?");

            fs::write(file, b"original")?;
            handle.update(app, |editor, window, cx| {
                editor.replace_and_mark_text_in_range(Some(6..6), "仮", None, window, cx);
                let selection = editor.display_selection();
                assert!(editor.save_all(cx));
                assert!(editor.status.is_none());
                assert!(editor.marked_range().is_none());
                assert_eq!(editor.vault().current_path(), Some(Path::new("other.md")));
                assert_eq!(editor.display_selection(), selection);
                assert!(!editor.has_unsaved_changes());
            })?;
            assert_eq!(fs::read(file)?, b"original!");
            assert_eq!(fs::read(other)?, "Other?仮".as_bytes());
            Ok(())
        })
    }

    #[test]
    fn save_all_only_writes_dirty_notes_even_if_the_clean_active_file_disappeared()
    -> gpui::Result<()> {
        with_note("original", |app, handle, file| {
            let other = file.with_file_name("other.md");
            fs::write(&other, "Other")?;
            handle.update(app, |editor, window, cx| {
                editor.replace_text_in_range(Some(8..8), "!", window, cx);
                assert!(editor.open_note(Path::new("other.md"), cx));
                editor.set_selected_text_range(1..3, window, cx);
            })?;
            fs::remove_file(other)?;
            handle.update(app, |editor, _, cx| {
                let selection = editor.display_selection();
                assert!(editor.save_all(cx));
                assert_eq!(editor.vault().current_path(), Some(Path::new("other.md")));
                assert_eq!(editor.display_selection(), selection);
                assert_eq!(editor.display_text(), "Other");
                assert!(!editor.has_unsaved_changes());
                assert!(editor.status.is_none());
            })?;
            assert!(!file.with_file_name("other.md").exists());
            assert_eq!(fs::read(file)?, b"original!");
            Ok(())
        })
    }

    #[test]
    fn save_conflict_keeps_the_in_progress_composition_as_a_draft() -> gpui::Result<()> {
        with_note("original", |app, editor, file| {
            fs::write(file, "external change")?;
            editor.update(app, |editor, window, cx| {
                editor.replace_and_mark_text_in_range(Some(8..8), "仮", None, window, cx);
                assert!(!editor.save(cx));
                assert!(editor.is_dirty());
                assert!(editor.status.is_some());
                assert_eq!(editor.display_text(), "original仮");
            })?;
            assert_eq!(fs::read_to_string(file)?, "external change");
            Ok(())
        })
    }
}
