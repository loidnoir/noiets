use std::{cell::RefCell, env, fs, path::PathBuf, process::ExitCode};

use editor::{Editor, EditorEvent, EditorTheme, LinkKind, TagColourStore};
use gpui::{
    App, AppContext, Bounds, Focusable, KeyBinding, Menu, MenuItem, TitlebarOptions, WindowBounds,
    WindowOptions, actions, px, size,
};

actions!(noiets, [Quit]);

const SAMPLE: &str = "Noiets\n\n\
This is a plain-text editor. Drag across a paragraph to select it, or use Shift with the arrow keys. Resize the window to see the text wrap without adding line breaks. Command–Left and Command–Right move to the ends of the row you can see; the up and down arrows keep your horizontal position even when a row is shorter.\n\n\
Unicode is welcome here: 🙂 👩🏽‍💻 🌱. 中文也可以输入。日本語の入力も試してみてください。Try composing a few characters with an input method, then undo the committed text.\n\n\
Open a UTF-8 file by passing its path on the command line. Edits stay in memory; this demo does not save anything.";

fn main() -> ExitCode {
    let (text, title) = if let Some(path) = env::args_os().nth(1).map(PathBuf::from) {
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

    gpui_platform::application().run(move |cx: &mut App| {
        editor::init(cx);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        cx.set_menus([Menu::new("Noiets").items([MenuItem::action("Quit Noiets", Quit)])]);

        let bounds = Bounds::centered(None, size(px(900.), px(700.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(title.into()),
                    ..Default::default()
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
                    editor
                });
                cx.subscribe(&editor, |_, event: &EditorEvent, cx| {
                    let EditorEvent::OpenLink { kind, target } = event;
                    if *kind == LinkKind::Url
                        && (target.starts_with("https://") || target.starts_with("http://"))
                    {
                        cx.open_url(target);
                    } else {
                        println!("{kind:?}: {target}");
                    }
                })
                .detach();
                window.focus(&editor.focus_handle(cx), cx);
                editor
            },
        )
        .expect("could not open the Noiets window");
        cx.activate(true);
    });
    ExitCode::SUCCESS
}
