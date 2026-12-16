use gpui::{Context, Window, WindowBackgroundAppearance};
use noiets_store::Settings;

use super::WritingWindow;

#[derive(Default)]
pub(super) struct EditorBackdrop {
    requested: bool,
    appearance: WindowBackgroundAppearance,
}

impl WritingWindow {
    pub(super) fn load_transparency(&mut self, settings: &Settings) {
        self.backdrop.requested = settings.transparency;
    }

    pub(super) fn render_transparency(&mut self, window: &Window) -> bool {
        let blurred =
            cfg!(target_os = "macos") && self.backdrop.requested && !window.is_fullscreen();
        let appearance = if blurred {
            WindowBackgroundAppearance::Blurred
        } else {
            WindowBackgroundAppearance::Opaque
        };
        if self.backdrop.appearance != appearance {
            window.set_background_appearance(appearance);
            self.backdrop.appearance = appearance;
        }
        blurred
    }

    pub(super) fn toggle_transparency(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !cfg!(target_os = "macos") {
            return;
        }
        let Some(path) = &self.settings_path else {
            eprintln!("Cannot save Noiets settings: no settings path");
            return;
        };
        let mut requested = false;
        if let Err(err) = Settings::update(path, |settings| {
            settings.transparency = !settings.transparency;
            requested = settings.transparency;
        }) {
            eprintln!("Cannot save Noiets settings: {err}");
            return;
        }
        self.backdrop.requested = requested;
        self.render_transparency(window);
        cx.notify();
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::{fs, io, path::Path, sync::Arc};

    use gpui::{
        AppContext, EntityInputHandler, HeadlessAppContext, TestApp, TestAppWindow, px, size,
    };
    use noiets_core::Vault;
    use noiets_editor::theme::{KODA_GLADE, KODA_MOSS};
    use noiets_store::Settings;

    use crate::app::WritingWindow;

    fn open(
        app: &mut TestApp,
        note: &Path,
        settings: &Path,
    ) -> io::Result<TestAppWindow<WritingWindow>> {
        let vault = Vault::open_file(note)?;
        Ok(app.open_window(|window, cx| {
            WritingWindow::with_layouts_and_settings(
                vault,
                "Writing".into(),
                |_| unreachable!(),
                settings.to_owned(),
                window,
                cx,
            )
        }))
    }

    #[test]
    fn toggles_and_restores_the_backdrop_without_losing_other_settings() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let note = root.path().join("Writing.md");
        let settings = root.path().join("settings.toml");
        fs::write(&note, "Draft")?;
        fs::write(
            &settings,
            "vim = false\nautosave = true\nnotes_width = 285\n[future]\nkeep = 42\n",
        )?;
        let mut app = TestApp::new();
        let mut shell = open(&mut app, &note, &settings)?;
        assert!(!shell.update(|shell, window, _| shell.render_transparency(window)));
        shell.update(WritingWindow::toggle_transparency);
        assert!(shell.update(|shell, window, _| shell.render_transparency(window)));
        assert_eq!(
            Settings::load(&settings)?,
            Settings {
                transparency: true,
                autosave: true,
                vim: false,
                notes_width: Some(noiets_store::SidebarWidth::Pixels(285)),
                ..Settings::default()
            },
        );
        assert!(fs::read_to_string(&settings)?.contains("[future]\nkeep = 42\n"));

        let mut reopened = open(&mut app, &note, &settings)?;
        assert!(reopened.update(|shell, window, _| shell.render_transparency(window)));
        reopened.update(WritingWindow::toggle_transparency);
        assert!(!reopened.update(|shell, window, _| shell.render_transparency(window)));
        assert!(!Settings::load(&settings)?.transparency);
        Ok(())
    }

    #[test]
    fn inline_code_fences_and_tables_share_the_same_blurred_fill() -> gpui::Result<()> {
        let root = tempfile::tempdir()?;
        let note = root.path().join("Writing.md");
        let settings = root.path().join("settings.toml");
        let source = concat!(
            "Draft with `inline code`.\n\n```rust\nlet value = 1;\n```\n\n",
            "| Heading | `label` |\n| --- | --- |\n| Value | Test |\n",
        );
        fs::write(&note, source)?;
        let vault = Vault::open_file(note)?;
        let mut app = HeadlessAppContext::with_platform(
            Arc::new(gpui::NoopTextSystem),
            Arc::new(()),
            gpui_platform::current_headless_renderer,
        );
        let shell = app.open_window(size(px(600.), px(400.)), |window, cx| {
            cx.new(|cx| {
                WritingWindow::with_layouts_and_settings(
                    vault,
                    "Writing".into(),
                    |_| unreachable!(),
                    settings,
                    window,
                    cx,
                )
            })
        })?;
        app.update_window(shell.into(), |_, w, _| w.activate_window())?;
        app.run_until_parked();
        let code = source.find("let value").unwrap();
        let inline = source.find("inline code").unwrap() + 3;
        let header = source.find("Heading").unwrap() + 3;
        let body = source.find("Value").unwrap() + 2;
        let sample = |app: &mut HeadlessAppContext, fill: u32, opacity: f32| -> gpui::Result<()> {
            app.update_window(shell.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            let samples = shell.update(app, |shell, window, cx| {
                shell.editor.update(cx, |editor, cx| {
                    let mut caret = |offset| {
                        editor
                            .bounds_for_range(offset..offset, window.bounds(), window, cx)
                            .unwrap()
                    };
                    let code_y = caret(code).center().y;
                    let inline = caret(inline).center();
                    let table = caret(header).center();
                    let cell = caret(body).center();
                    let fenced = gpui::point(window.viewport_size().width / 2., code_y);
                    let scale = window.scale_factor();
                    let quads = window.painted_quads();
                    let mut samples = Vec::new();
                    for (name, sample, tinted) in [
                        ("fenced", fenced, true),
                        ("inline", inline, true),
                        ("table header", table, true),
                        ("table cell", cell, opacity < 1.),
                    ] {
                        let x = (f32::from(sample.x) * scale).round() as u32;
                        let y = (f32::from(sample.y) * scale).round() as u32;
                        samples.push((name, x, y, tinted));
                        if !tinted {
                            continue;
                        }
                        let sample = sample.scale(scale);
                        let background = quads
                            .iter()
                            .rfind(|quad| {
                                quad.bounds.contains(&sample)
                                    && quad.content_mask.bounds.contains(&sample)
                            })
                            .and_then(|quad| quad.background.as_solid());
                        assert_eq!(
                            background,
                            Some(gpui::rgb(fill).opacity(opacity).into()),
                            "{name} fill for #{fill:06x}"
                        );
                    }
                    samples
                })
            })?;
            let image = app.capture_screenshot(shell.into())?;
            let [_, r, g, b] = fill.to_be_bytes();
            let shell = image.get_pixel(image.width() / 2, image.height() * 3 / 4).0;
            for (name, x, y, tinted) in samples {
                let block = image.get_pixel(x, y).0;
                let alpha = if tinted { opacity } else { 0. };
                for ((actual, base), tint) in block.into_iter().zip(shell).zip([r, g, b, 255]) {
                    let expected = f32::from(base) * (1. - alpha) + f32::from(tint) * alpha;
                    assert!(
                        (f32::from(actual) - expected).abs() <= 1.,
                        "{name}: {block:?} over {shell:?}"
                    );
                }
            }
            Ok(())
        };
        let toggle_fullscreen = |app: &mut HeadlessAppContext| -> gpui::Result<()> {
            shell.update(app, |_, window, _| window.toggle_fullscreen())?;
            app.run_until_parked();
            Ok(())
        };
        let move_caret = |app: &mut HeadlessAppContext, offset| {
            shell.update(app, |shell, window, cx| {
                shell.editor.update(cx, |editor, cx| {
                    editor.set_selected_text_range(offset..offset, window, cx);
                });
            })
        };
        for (palette, blurred) in [(KODA_GLADE, 0xffffff), (KODA_MOSS, 0x0a0e10)] {
            app.update(|cx| cx.set_global(palette));
            move_caret(&mut app, 0)?;
            sample(&mut app, palette.code_bg, 1.)?;
            shell.update(&mut app, WritingWindow::toggle_transparency)?;
            sample(&mut app, blurred, 0.4)?;
            move_caret(&mut app, code)?;
            sample(&mut app, blurred, 0.4)?;
            toggle_fullscreen(&mut app)?;
            sample(&mut app, palette.code_bg, 1.)?;
            toggle_fullscreen(&mut app)?;
            sample(&mut app, blurred, 0.4)?;
            shell.update(&mut app, WritingWindow::toggle_transparency)?;
            sample(&mut app, palette.code_bg, 1.)?;
        }
        Ok(())
    }

    #[test]
    fn invalid_settings_never_enable_transparency_or_get_replaced() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let note = root.path().join("Writing.md");
        let settings = root.path().join("settings.toml");
        fs::write(&note, "Draft")?;
        let invalid = "transparency = true\n[unfinished";
        fs::write(&settings, invalid)?;
        let mut app = TestApp::new();
        let mut shell = open(&mut app, &note, &settings)?;
        assert!(!shell.update(|shell, window, _| shell.render_transparency(window)));
        shell.update(WritingWindow::toggle_transparency);
        assert!(!shell.update(|shell, window, _| shell.render_transparency(window)));
        assert_eq!(fs::read_to_string(settings)?, invalid);
        Ok(())
    }
}
