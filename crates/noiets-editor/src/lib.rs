mod editor;
mod input;
mod print;
mod raster;
mod source;
mod surface;
mod table;
pub mod theme;

pub use editor::Editor;
pub use print::PrintDocument;
pub use surface::MarkdownPreview;

pub enum VimEvent {
    PaneLeft,
    PaneRight,
    Quit,
}

impl gpui::EventEmitter<VimEvent> for Editor {}

pub struct LinkClicked(pub String);

impl gpui::EventEmitter<LinkClicked> for Editor {}
