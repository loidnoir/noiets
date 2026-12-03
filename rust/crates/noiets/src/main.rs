mod image_paths;

use std::{
    cell::RefCell,
    env, fs,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
};

use editor::{Editor, EditorEvent, EditorTheme, ImageSource, LinkKind, TagColourStore};
use gpui::{
    App, AppContext, Bounds, Focusable, KeyBinding, Menu, MenuItem, TitlebarOptions, WindowBounds,
    WindowOptions, actions, point, px, size,
};
use image_paths::{ImagePaths, file_url};

actions!(noiets, [Quit]);

const SAMPLE: &str = "Noiets\n\n\
This is a plain-text editor. Drag across a paragraph to select it, or use Shift with the arrow keys. Resize the window to see the text wrap without adding line breaks. Command–Left and Command–Right move to the ends of the row you can see; the up and down arrows keep your horizontal position even when a row is shorter.\n\n\
Unicode is welcome here: 🙂 👩🏽‍💻 🌱. 中文也可以输入。日本語の入力も試してみてください。Try composing a few characters with an input method, then undo the committed text.\n\n\
Open a UTF-8 file by passing its path on the command line. Edits stay in memory; this demo does not save anything.";

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let (mut note, mut vault) = (None, None);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--vault") if vault.is_none() => {
                let Some(dir) = args.next() else {
                    return usage();
                };
                vault = Some(PathBuf::from(dir));
            }
            Some(arg) if arg.starts_with('-') => return usage(),
            _ if note.is_none() => note = Some(PathBuf::from(arg)),
            _ => return usage(),
        }
    }
    let folder = note
        .as_ref()
        .and_then(|path| path.parent())
        .map(Path::to_owned);
    let paths = ImagePaths::new(folder, vault);
    let (text, title) = if let Some(path) = note {
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) => {
                eprintln!("Noiets: {}: {error}", path.display());
                return ExitCode::FAILURE;
            }
        };
        let title = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();
        (text, title)
    } else {
        (SAMPLE.to_owned(), "Noiets".to_owned())
    };

    let platform = gpui_platform::current_platform(false);
    let text_system = platform.text_system();
    gpui::Application::with_platform(platform).run(move |cx: &mut App| {
        editor::init_with_text_system(cx, text_system);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        cx.set_menus([Menu::new("Noiets").items([MenuItem::action("Quit Noiets", Quit)])]);

        let bounds = Bounds::centered(None, size(px(900.), px(700.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(title.into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(20.), px(18.))),
                }),
                ..Default::default()
            },
            |window, cx| {
                let mut tags = TagColourStore::default();
                tags.prepare_document(&text);
                let tags = RefCell::new(tags);
                let editor = cx.new(|cx| {
                    let mut editor = Editor::new(&text, EditorTheme::standard(cx), cx);
                    editor.set_tag_colour_provider(
                        Some(Box::new(move |name| tags.borrow_mut().colour(name))),
                        cx,
                    );
                    editor.set_image_resolver(
                        Some(Arc::new(move |reference| paths.resolve(reference))),
                        cx,
                    );
                    editor
                });
                cx.subscribe(&editor, |_, event: &EditorEvent, cx| match event {
                    EditorEvent::OpenLink {
                        kind: LinkKind::Url,
                        target,
                    } if is_http(target) => cx.open_url(target),
                    EditorEvent::OpenLink { kind, target } => println!("{kind:?}: {target}"),
                    EditorEvent::OpenImage {
                        source: ImageSource::Local(path),
                        ..
                    } => {
                        if let Some(url) = file_url(path) {
                            cx.open_url(&url);
                        }
                    }
                    EditorEvent::OpenImage {
                        source: ImageSource::Remote(url),
                        ..
                    } if is_http(url) => cx.open_url(url),
                    EditorEvent::OpenImage { .. } => {}
                })
                .detach();
                window.focus(&editor.focus_handle(cx), cx);
                editor
            },
        )
        .expect("could not open the Noiets window");
        if env::var_os("NOIETS_BACKGROUND").is_none() {
            cx.activate(true);
        }
    });
    ExitCode::SUCCESS
}

fn usage() -> ExitCode {
    eprintln!("usage: noiets [--vault <dir>] [note]");
    ExitCode::FAILURE
}

fn is_http(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}
