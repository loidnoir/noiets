use super::{Command, Destination, Target};
use gpui::{Svg, prelude::*, px, rgb, svg};
use noiets_editor::theme::Palette;

const TRANSPARENCY: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 18 18"><path fill-rule="evenodd" d="M9 1a8 8 0 1 0 0 16A8 8 0 1 0 9 1M9 2.4a6.6 6.6 0 0 1 0 13.2Z"/></svg>"#;
const EXPORT: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 18 18"><path fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" d="M5 7H3v9h12V7h-2M9 11V1.5M5.5 5 9 1.5 12.5 5"/></svg>"#;
const RESTORE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 18 18"><path d="M2 2v7h7L6.1 6.1A4.8 4.8 0 1 1 5 11H2.3A7.3 7.3 0 1 0 4.4 4.4Z"/></svg>"#;
const VIM: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 18 18"><path d="M1 2h4.5L9 13l3.5-11H17l-5.5 14h-5Z"/></svg>"#;

pub(super) fn item(target: &Target, palette: Palette) -> Option<Svg> {
    use Command::*;
    let data: &[u8] = match target {
        Target::Command(Note) => include_bytes!("../../../assets/icons/AddDocument.svg"),
        Target::Command(NoteFromTemplate) => include_bytes!("../../../assets/icons/Template.svg"),
        Target::Command(Folder) => include_bytes!("../../../assets/icons/AddFolder.svg"),
        Target::Command(OpenTrash | TrashNote) => {
            include_bytes!("../../../assets/icons/Trash.svg")
        }
        Target::Command(Sidebar) => include_bytes!("../../../assets/icons/Sidebar.svg"),
        Target::Command(Transparency) => TRANSPARENCY,
        Target::Command(Reveal) => include_bytes!("../../../assets/icons/Finder.svg"),
        Target::Command(Docs) => include_bytes!("../../../assets/icons/Docs.svg"),
        Target::Command(Save) => include_bytes!("../../../assets/icons/Save.svg"),
        Target::Command(ExportPdf) => EXPORT,
        Target::Command(Restore) => RESTORE,
        Target::Command(ToggleVim) => VIM,
        Target::Destination(Destination::Layout(_)) | Target::Folder(_) => {
            include_bytes!("../../../assets/icons/Folder.svg")
        }
        Target::Destination(Destination::Note(_)) => {
            include_bytes!("../../../assets/icons/Document.svg")
        }
        Target::Destination(Destination::Tag(_)) => return None,
    };
    let color = match target {
        Target::Command(Reveal) => 0x65b4f7,
        Target::Destination(Destination::Layout(_)) => palette.layout,
        _ => palette.muted,
    };
    Some(
        svg()
            .data(data)
            .text_color(rgb(color))
            .size(px(18.))
            .flex_none(),
    )
}
