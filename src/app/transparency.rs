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
    fn code_and_headers_stay_solid_while_table_body_and_quotes_share_glass() -> gpui::Result<()> {
        let root = tempfile::tempdir()?;
        let note = root.path().join("Writing.md");
        let settings = root.path().join("settings.toml");
        let source = concat!(
            "Draft with `inline code`.\n\n```rust\nlet value = 1;\n```\n\n",
            "| Heading | `label` |\n| --- | --- |\n| Value | Test |\n\n",
            "> First quote line\n> Second quote line\n",
        );
        fs::write(&note, source)?;
        let vault = Vault::open_file(note)?;
        let mut app = HeadlessAppContext::with_platform(
            Arc::new(gpui::NoopTextSystem),
            Arc::new(()),
            gpui_platform::current_headless_renderer,
        );
        let shell = app.open_window(size(px(600.), px(500.)), |window, cx| {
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
        let label = source.find("label").unwrap() + 2;
        let body = source.find("Value").unwrap() + 2;
        let quote_start = source.find("First quote").unwrap();
        let quote_end = source.find("Second quote").unwrap();
        let sample = |app: &mut HeadlessAppContext,
                      table_bg: u32,
                      glass: bool|
         -> gpui::Result<()> {
            app.update_window(shell.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            let (base, body, insets, overlays) = shell.update(app, |shell, window, cx| {
                shell.editor.update(cx, |editor, cx| {
                    let viewport = window.viewport_size();
                    let mut caret = |offset| {
                        editor
                            .bounds_for_range(offset..offset, window.bounds(), window, cx)
                            .unwrap()
                            .center()
                    };
                    let center = |y| gpui::point(viewport.width / 2., y);
                    let base = center(viewport.height * 0.75);
                    let body = caret(body);
                    let rule = body.y - px(noiets_editor::theme::Metrics::TABLE_ROW / 2.);
                    let insets = [
                        ("fenced code", center(caret(code).y)),
                        ("inline code", caret(inline)),
                        ("header code", caret(label)),
                        ("above header rule", gpui::point(body.x, rule - px(3.))),
                        ("table header", caret(header)),
                    ];
                    let first_y = caret(quote_start).y;
                    let last_y = caret(quote_end).y;
                    let overlays = [
                        ("quote start", center(first_y)),
                        ("quote join", center((first_y + last_y) / 2.)),
                        ("quote end", center(last_y)),
                        ("below header rule", gpui::point(body.x, rule + px(3.))),
                    ];
                    let scale = window.scale_factor();
                    let quads = window.painted_quads();
                    let background_at = |point: gpui::Point<gpui::Pixels>| {
                        let point = point.scale(scale);
                        quads
                            .iter()
                            .rfind(|quad| {
                                quad.bounds.contains(&point)
                                    && quad.content_mask.bounds.contains(&point)
                            })
                            .and_then(|quad| quad.background.as_solid())
                    };
                    let pixel = |point: gpui::Point<gpui::Pixels>| {
                        let point = point.scale(scale);
                        (
                            point.x.as_f32().round() as u32,
                            point.y.as_f32().round() as u32,
                        )
                    };
                    let inset = Some(gpui::rgb(table_bg).into());
                    for (name, point) in insets {
                        assert_eq!(background_at(point), inset, "{name} fill (glass: {glass})");
                    }
                    let body_fill = background_at(body);
                    if glass {
                        assert_ne!(body_fill, background_at(base), "missing table body overlay");
                        assert_ne!(body_fill, inset, "table body uses the solid inset");
                        assert_eq!(body_fill.expect("table body overlay").a, 0.8);
                    } else {
                        assert_eq!(body_fill, background_at(base), "opaque table body fill");
                    }
                    for (name, point) in overlays {
                        assert_eq!(
                            background_at(point),
                            body_fill,
                            "{name} fill (glass: {glass})"
                        );
                    }
                    (
                        pixel(base),
                        pixel(body),
                        insets.map(|(name, point)| (name, pixel(point))),
                        overlays.map(|(name, point)| (name, pixel(point))),
                    )
                })
            })?;
            let image = app.capture_screenshot(shell.into())?;
            let pixel = |(x, y)| image.get_pixel(x, y).0;
            let base = pixel(base);
            let body = pixel(body);
            let [_, r, g, b] = table_bg.to_be_bytes();
            for (name, point) in insets {
                let actual = pixel(point);
                assert!(
                    actual
                        .into_iter()
                        .zip([r, g, b, 255])
                        .all(|(a, b)| a.abs_diff(b) <= 1),
                    "{name} pixel (glass: {glass}): {actual:?}"
                );
            }
            if glass {
                let [.., (_, header)] = insets;
                let header = pixel(header);
                let contrast = body[..3]
                    .iter()
                    .zip(header)
                    .map(|(&body, header)| body.abs_diff(header))
                    .max()
                    .unwrap();
                assert!(
                    contrast >= 8,
                    "table body {body:?} and header {header:?} lack contrast"
                );
            } else {
                assert_eq!(body, base, "opaque table body pixel");
            }
            for (name, point) in overlays {
                assert_eq!(pixel(point), body, "{name} pixel (glass: {glass})");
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
        for palette in [KODA_GLADE, KODA_MOSS] {
            app.update(|cx| cx.set_global(palette));
            move_caret(&mut app, 0)?;
            sample(&mut app, palette.table_bg, false)?;
            shell.update(&mut app, WritingWindow::toggle_transparency)?;
            sample(&mut app, palette.table_bg, true)?;
            move_caret(&mut app, code)?;
            sample(&mut app, palette.table_bg, true)?;
            toggle_fullscreen(&mut app)?;
            sample(&mut app, palette.table_bg, false)?;
            toggle_fullscreen(&mut app)?;
            sample(&mut app, palette.table_bg, true)?;
            shell.update(&mut app, WritingWindow::toggle_transparency)?;
            sample(&mut app, palette.table_bg, false)?;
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
