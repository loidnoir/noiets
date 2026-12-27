use super::*;
use crate::app::vim::{FILTER_CONTEXT, SHELL};
use jiff::Timestamp;
use std::ops::Range;

const FOLDER: &[u8] = include_bytes!("../../../assets/icons/Folder.svg");
const SEARCH:&[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 18 18"><g stroke="black" stroke-width="1.8" fill="none" stroke-linecap="round"><circle cx="7.5" cy="7.5" r="5.5"/><path d="M11.5 11.5L16 16"/></g></svg>"#;
const TRASH: &[u8] = include_bytes!("../../../assets/icons/Trash.svg");
pub(super) const TEMPLATE: &[u8] = include_bytes!("../../../assets/icons/Template.svg");
const FILTER:&[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 18 18"><path stroke="black" fill="none" stroke-width="1.5" stroke-linejoin="round" d="M2 3h14l-5.5 6.5V16l-3-2V9.5Z"/></svg>"#;

const CHEVRON_DOWN: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><path d="M2 4l4 4 4-4" fill="none" stroke="black" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"/></svg>"#;
const CHEVRON_RIGHT: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><path d="M4 2l4 4-4 4" fill="none" stroke="black" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"/></svg>"#;

pub(in crate::app) const NAVIGATION_WIDTH: f32 = 238. / 1120.;
pub(in crate::app) const NOTES_WIDTH: f32 = 304. / 1120.;

fn panel(colors: Palette, width: Pixels) -> Div {
    div()
        .h_full()
        .w(width)
        .flex_none()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .flex_col()
        .bg(rgb(colors.bg))
        .border_r_1()
        .border_color(rgb(colors.marker).opacity(0.22))
        .text_size(px(14.))
        .line_height(px(19.))
}

pub(super) fn icon(data: &'static [u8], color: u32) -> Svg {
    svg()
        .data(data)
        .flex_none()
        .size(px(16.))
        .text_color(rgb(color))
}

pub(super) const FIELD_HEIGHT: Pixels = px(30.);

pub(super) fn search_field(
    colors: Palette,
    symbol: &'static [u8],
    focused: bool,
    field: &Entity<Field>,
    vim_filter: bool,
) -> Div {
    div()
        .relative()
        .flex()
        .w_full()
        .h(FIELD_HEIGHT)
        .px(px(7.))
        .gap(px(5.))
        .items_center()
        .rounded_md()
        .bg(rgb(colors.marker).opacity(0.09))
        .border_1()
        .border_color(if focused {
            rgb(colors.heading).opacity(0.55)
        } else {
            rgb(colors.marker).opacity(0.17)
        })
        .child(icon(symbol, colors.marker))
        .child(
            div()
                .flex_1()
                .h_full()
                .min_w_0()
                .when(vim_filter, |input| input.key_context(FILTER_CONTEXT))
                .child(field.clone()),
        )
}

fn action(label: &'static str, colors: Palette) -> Stateful<Div> {
    div()
        .id(label)
        .cursor_pointer()
        .text_size(px(12.))
        .text_color(rgb(colors.heading))
        .font_weight(FontWeight::MEDIUM)
        .truncate()
        .hover(|s| s.underline())
        .child(label)
}

fn pane_keys(handle: &FocusHandle, cx: &Context<WritingWindow>) -> Div {
    div()
        .size_0()
        .flex_none()
        .track_focus(handle)
        .key_context(SHELL)
        .capture_key_down(cx.listener(WritingWindow::create_at_cursor))
        .capture_key_down(cx.listener(WritingWindow::item_key_down))
}

impl Sidebar {
    pub(in crate::app) fn navigation(
        &self,
        vault: &Vault,
        width: Pixels,
        colors: Palette,
        vim: bool,
        window: &Window,
        cx: &Context<WritingWindow>,
    ) -> Div {
        use super::disclosure::{FolderRow, ROW_HEIGHT};

        let tree_focused = vim && self.tree_focus.is_focused(window);
        let visual = if tree_focused {
            self.visual_tree_folders(vault)
        } else {
            HashSet::new()
        };
        let row = |label: String, symbol: Svg| {
            div()
                .flex()
                .h(ROW_HEIGHT)
                .w_full()
                .items_center()
                .gap((width * 0.04).min(px(8.)))
                .pl((width * 0.035).min(px(7.)))
                .pr((width * 0.025).min(px(5.)))
                .when(width < px(80.), |s| s.px(px(1.)).gap(px(1.)))
                .rounded_md()
                .child(symbol.size(px(18.)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(single_line(&label).into_owned()),
                )
        };
        let navigation = |label: String,
                          symbol: Svg,
                          location: Location,
                          id: ElementId,
                          interactive| {
            let selected = self.location == location;
            let focused = tree_focused && interactive && self.tree_cursor == location;
            let in_range =
                interactive && matches!(&location, Location::Folder(path) if visual.contains(path));
            row(label, symbol)
                    .id(id)
                    .when(interactive && !selected && !focused && !in_range, |s| {
                        s.hover(|s| s.bg(rgb(colors.marker).opacity(0.1)))
                    })
                    .when(in_range, |s| s.bg(rgb(colors.heading).opacity(0.16)))
                    .when(focused || selected && !tree_focused, |s| {
                        s.bg(rgb(colors.heading).opacity(if in_range { 0.30 } else { 0.20 }))
                    })
                    .when(interactive, |s| {
                        s.cursor_pointer().on_click(cx.listener(move |this, _, w, cx| {
                            if !matches!(&location, Location::Folder(path) if !this.folder_is_visible(path)) {
                                this.browse(location.clone(), w, cx);
                            }
                        }))
                    })
        };
        let mut tree = div()
            .id("locations")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.folders)
            .px((width * 0.04).min(px(9.)))
            .pb(px(14.))
            .child(
                navigation(
                    "Templates".into(),
                    icon(TEMPLATE, colors.marker),
                    Location::Templates,
                    "templates".into(),
                    true,
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, event: &MouseDownEvent, w, cx| {
                        this.show_context_menu(TEMPLATES.into(), true, event.position, w, cx);
                    }),
                ),
            )
            .child(navigation(
                "Search".into(),
                icon(SEARCH, colors.marker),
                Location::Search,
                ("location", 1usize).into(),
                true,
            ))
            .child(navigation(
                "Trash".into(),
                icon(TRASH, colors.marker),
                Location::Trash,
                ("location", 0usize).into(),
                true,
            ));
        if !self.layouts.is_empty() {
            tree = tree.child(div().h(px(16.)));
            for (i, layout) in self.layouts.iter().enumerate() {
                tree = tree.child(
                    navigation(
                        layout.name.clone(),
                        icon(FOLDER, colors.layout),
                        Location::Layout(i),
                        ("location", 2 + i).into(),
                        true,
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, w, cx| {
                            this.show_layout_context_menu(i, event.position, w, cx);
                        }),
                    ),
                );
            }
        }
        tree = tree.child(div().h(px(16.)));
        for FolderRow {
            path,
            progress,
            height,
            interactive,
        } in self.render_folder_rows(vault, window, cx)
        {
            if height == px(0.) {
                tree = tree.child(div().h_0());
                continue;
            }
            let depth = path.components().count();
            let location = Location::Folder(path.to_owned());
            let selected = self.location == location
                || interactive
                    && (tree_focused && self.tree_cursor == location || visual.contains(path));
            let branch = Self::first_child(vault, path).is_some();
            let folder = navigation(
                folder_name(vault, path),
                icon(FOLDER, colors.marker),
                location,
                std::sync::Arc::<Path>::from(path).into(),
                interactive,
            )
            .when(interactive, |row| {
                let path = path.to_owned();
                row.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, w, cx| {
                        if this.folder_is_visible(&path) {
                            this.show_context_menu(path.clone(), true, event.position, w, cx);
                        }
                    }),
                )
            })
            .when(branch, |row| {
                let chevron = icon(
                    if progress == 1. {
                        CHEVRON_DOWN
                    } else {
                        CHEVRON_RIGHT
                    },
                    colors.muted,
                )
                .size(px(12.))
                .when(progress > 0. && progress < 1., |svg| {
                    svg.with_transformation(Transformation::rotate(radians(
                        progress * std::f32::consts::FRAC_PI_2,
                    )))
                });
                let path = path.to_owned();
                row.group("folder-row").child(
                    div()
                        .id("expand")
                        .w(px(16.))
                        .h_full()
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(!selected, |arrow| arrow.opacity(0.))
                        .when(interactive && !selected, |arrow| {
                            arrow.group_hover("folder-row", |s| s.opacity(1.))
                        })
                        .child(chevron)
                        .when(interactive, |arrow| {
                            arrow.on_click(cx.listener(move |this, _, w, cx| {
                                cx.stop_propagation();
                                this.toggle_folder(&path, w, cx);
                            }))
                        }),
                )
            });
            tree = tree.child(
                div()
                    .w_full()
                    .pl(((width * 0.075).min(px(15.)) * depth as f32)
                        .min((width - px(68.)).max(px(0.))))
                    .when(height < ROW_HEIGHT, |clip| clip.h(height).overflow_hidden())
                    .child(folder),
            );
        }
        let controls_overlap = width < px(80.);
        let tint = rgb(colors.marker).opacity(0.08);
        panel(colors, width)
            .text_size(px(15.))
            .font_weight(FontWeight::MEDIUM)
            .when(controls_overlap, |s| s.border_r_0())
            .when(!controls_overlap, |s| s.bg(rgb(colors.bg).blend(tint)))
            .child(WritingWindow::titlebar(cx).h(px(noiets_editor::theme::Metrics::TITLEBAR + 1.)))
            .when(vim, |panel| {
                panel.child(if self.tree_search.is_some() {
                    div()
                        .size_0()
                        .flex_none()
                        .track_focus(&self.tree_focus)
                        .key_context("NoietsVimShell tree tree-search")
                        .on_key_down(cx.listener(WritingWindow::tree_search_key_down))
                } else {
                    pane_keys(&self.tree_focus, cx)
                        .key_context("NoietsVimShell tree")
                        .on_key_down(cx.listener(WritingWindow::tree_key_down))
                })
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .when(controls_overlap, |s| {
                        s.bg(tint)
                            .border_r_1()
                            .border_color(rgb(colors.marker).opacity(0.22))
                    })
                    .child(tree),
            )
    }

    pub(in crate::app) fn list(
        &self,
        vault: &Vault,
        width: Pixels,
        colors: Palette,
        vim: bool,
        window: &Window,
        cx: &Context<WritingWindow>,
    ) -> Div {
        let query = self.filter.read(cx).text();
        let focused = self.filter.focus_handle(cx).is_focused(window);
        let picking = self.picker.is_some();
        let searching = self.location == Location::Search || focused || picking;
        let filtered =
            !searching && !query.is_empty() && !matches!(self.location, Location::Layout(_));
        let titlebar = WritingWindow::titlebar(cx)
            .when(!searching, |bar| bar.h(px(37.)))
            .when(filtered, |bar| {
                bar.child(
                    action("Filtered", colors)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|this, _, w, cx| this.focus_filter(w, cx))),
                )
            });
        let mut header = div()
            .w_full()
            .flex_none()
            .px((window.viewport_size().width * 0.012).min(px(12.)));
        if picking {
            header = header
                .pb(px(10.))
                .child(self.template_field(vault, colors, window, cx));
        } else if searching {
            let popup = self.filter_completion_popup(vault, colors, window, cx);
            header = header.pb(px(10.)).child(
                search_field(colors, FILTER, focused, &self.filter, vim)
                    .when_some(popup, |row, popup| row.child(popup))
                    .when(!query.is_empty(), |d| {
                        d.child(action("×", colors).text_size(px(16.)).on_click(cx.listener(
                            |this, _, w, cx| {
                                if let Some(bar) = &mut this.sidebar {
                                    bar.filter.update(cx, |f, cx| f.set_text("", cx));
                                    w.focus(&bar.filter.focus_handle(cx), cx);
                                    bar.notes = UniformListScrollHandle::new();
                                    bar.refresh(this.editor.read(cx).vault(), "");
                                    cx.notify();
                                }
                            },
                        )))
                    }),
            );
        }
        let tools = div()
            .flex()
            .flex_wrap()
            .items_center()
            .w_full()
            .gap_x(px(9.))
            .mt(px(7.))
            .justify_end();
        if !picking && self.store.is_some() {
            match self.location {
                Location::Search if self.naming => {
                    header = header
                        .child(
                            div()
                                .w_full()
                                .mt(px(7.))
                                .h(px(27.))
                                .rounded_md()
                                .px(px(5.))
                                .bg(rgb(colors.marker).opacity(0.1))
                                .child(self.name.clone()),
                        )
                        .child(
                            tools
                                .child(action("Save", colors).on_click(
                                    cx.listener(|this, _, w, cx| this.persist_layout(w, cx)),
                                ))
                                .child(action("Cancel", colors).on_click(
                                    cx.listener(|this, _, w, cx| this.cancel_layout(w, cx)),
                                )),
                        );
                }
                Location::Search if !query.trim().is_empty() => {
                    header = header.child(
                        tools.child(
                            action("Save Layout", colors)
                                .on_click(cx.listener(|this, _, w, cx| this.begin_layout(w, cx))),
                        ),
                    );
                }
                Location::Layout(ix) if single_line(&self.layouts[ix].query) != query => {
                    header = header.child(
                        tools
                            .child(action("Reset", colors).on_click(cx.listener(
                                move |this, _, w, cx| this.browse(Location::Layout(ix), w, cx),
                            )))
                            .child(action("Update Layout", colors).on_click(
                                cx.listener(|this, _, w, cx| this.persist_layout(w, cx)),
                            )),
                    );
                }
                _ => {}
            }
        }
        if let Some(message) = &self.message {
            header = header.child(
                div()
                    .text_size(px(12.))
                    .mt(px(6.))
                    .line_clamp(3)
                    .child(single_line(message).into_owned()),
            );
        }
        let header = div()
            .w_full()
            .flex_none()
            .border_b_1()
            .border_color(rgb(colors.marker).opacity(0.22))
            .child(titlebar)
            .child(header);
        let list = panel(colors, width).child(header).when(vim, |panel| {
            panel.child(
                pane_keys(&self.list_focus, cx).when(self.location != Location::Trash, |keys| {
                    keys.on_key_down(cx.listener(WritingWindow::note_key_down))
                }),
            )
        });
        if self.results.is_empty() {
            let label = if self.location == Location::Trash {
                if query.trim().is_empty() {
                    "Trash is empty"
                } else {
                    "No matching items"
                }
            } else if self.location == Location::Templates {
                if query.trim().is_empty() {
                    "No templates"
                } else {
                    "No matching templates"
                }
            } else if !query.trim().is_empty() {
                "No matching notes"
            } else if matches!(self.location, Location::Folder(_)) {
                "Empty folder"
            } else {
                "No notes"
            };
            return list.child(
                div()
                    .mt(px(32.))
                    .text_size(px(13.))
                    .text_center()
                    .text_color(rgb(colors.muted))
                    .child(label),
            );
        }
        list.child(
            uniform_list(
                "notes",
                self.results.len(),
                cx.processor(move |this, range: Range<usize>, window, cx| {
                    let Some(bar) = this.sidebar.as_ref() else {
                        return Vec::new();
                    };
                    let editor = this.editor.read(cx);
                    let vault = editor.vault();
                    let focused = (editor.vim_enabled() && bar.list_focus.is_focused(window))
                        .then(|| bar.focused_note())
                        .flatten();
                    let visual = focused.and_then(|row| bar.note_keys.selection(row));
                    let selected = focused.map(|row| bar.results[row]).or_else(|| {
                        if bar.location == Location::Trash {
                            bar.trash.preview.as_ref().map(|p| p.index)
                        } else {
                            bar.active
                        }
                    });
                    range
                        .map(|index| {
                            let ix = bar.results[index];
                            if bar.location == Location::Trash {
                                let item = &bar.trash.entries[ix];
                                let row = if !item.is_folder
                                    && let Some(note) = item.notes.first()
                                {
                                    note_row(note, width, colors, window)
                                } else {
                                    let count = item.notes.len();
                                    div()
                                        .w_full()
                                        .h(px(94.))
                                        .px(px(13.))
                                        .flex()
                                        .flex_col()
                                        .justify_center()
                                        .gap(px(3.))
                                        .overflow_hidden()
                                        .border_b_1()
                                        .border_color(rgb(colors.marker).opacity(0.20))
                                        .child(
                                            div()
                                                .w_full()
                                                .flex()
                                                .items_center()
                                                .gap(px(5.))
                                                .when(item.is_folder, |row| {
                                                    row.child(icon(FOLDER, colors.marker))
                                                })
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .truncate()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .child(
                                                            single_line(&folder_name(
                                                                vault,
                                                                &item.original,
                                                            ))
                                                            .into_owned(),
                                                        ),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.))
                                                .text_color(rgb(colors.heading))
                                                .child(if item.preview_error.is_some() {
                                                    "Preview unavailable".to_string()
                                                } else if count == 1 {
                                                    "1 note".to_string()
                                                } else {
                                                    format!("{count} notes")
                                                }),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(12.))
                                                .text_color(rgb(colors.muted))
                                                .child(
                                                    single_line(&item.original.to_string_lossy())
                                                        .into_owned(),
                                                ),
                                        )
                                };
                                return row
                                    .id(("trash", index))
                                    .cursor_pointer()
                                    .when(selected != Some(ix), |s| {
                                        s.hover(|s| s.bg(rgb(colors.marker).opacity(0.07)))
                                    })
                                    .when(selected == Some(ix), |s| {
                                        s.bg(rgb(colors.heading).opacity(0.20))
                                    })
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.preview_trash(ix, None, w, cx)
                                    }));
                            }
                            let item = bar.summary(vault, ix);
                            let path = item.note.path.clone();
                            let target = path.clone();
                            note_row(item, width, colors, window)
                                .id(("note", index))
                                .cursor_pointer()
                                .when(selected != Some(ix) && visual.is_none(), |s| {
                                    s.hover(|s| s.bg(rgb(colors.marker).opacity(0.07)))
                                })
                                .when(
                                    visual.as_ref().is_some_and(|range| range.contains(&index)),
                                    |s| s.bg(rgb(colors.heading).opacity(0.16)),
                                )
                                .when(selected == Some(ix), |s| {
                                    s.bg(rgb(colors.heading).opacity(if visual.is_some() {
                                        0.30
                                    } else {
                                        0.20
                                    }))
                                })
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(move |this, event: &MouseDownEvent, w, cx| {
                                        this.show_context_menu(
                                            target.clone(),
                                            false,
                                            event.position,
                                            w,
                                            cx,
                                        )
                                    }),
                                )
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.choose_note(path.clone(), w, cx)
                                }))
                        })
                        .collect()
                }),
            )
            .track_scroll(&self.notes)
            .flex_1()
            .min_h_0()
            .w_full(),
        )
    }
}

pub(super) fn note_time(
    note: &noiets_core::Note,
    now: Timestamp,
    fits: impl FnOnce(&str) -> bool,
) -> String {
    if let Some(date) = note.date {
        return date.strftime("%d.%m.%Y").to_string();
    }
    let age = now.as_second() - note.updated_at.as_second();
    let (units, unit, short) = match age {
        ..60 => return "now".to_string(),
        60..3600 => (age / 60, "minute", "m"),
        3600..86400 => (age / 3600, "hour", "h"),
        86400..604800 => (age / 86400, "day", "d"),
        604800..2592000 => (age / 604800, "week", "w"),
        2592000..31536000 => (age / 2592000, "month", "mo"),
        _ => (age / 31536000, "year", "y"),
    };
    let plural = if units == 1 { "" } else { "s" };
    let long = format!("{units} {unit}{plural} ago");
    if fits(&long) {
        long
    } else {
        format!("{units}{short}")
    }
}

fn note_progress(done: usize, total: usize, colors: Palette) -> Div {
    div()
        .flex_none()
        .w(NOTE_PROGRESS_WIDTH)
        .h(px(6.))
        .rounded_full()
        .bg(rgb(colors.marker).opacity(0.25))
        .when(done > 0 && total > 0, |bar| {
            bar.child(
                div()
                    .w(relative(done.min(total) as f32 / total as f32))
                    .h_full()
                    .rounded_full()
                    .bg(rgb(colors.muted)),
            )
        })
}

const NOTE_DETAIL_GAP: Pixels = px(6.);
const NOTE_PROGRESS_WIDTH: Pixels = px(38.);
const NOTE_TAG_PADDING: Pixels = px(5.);

fn note_tag(label: String, color: Hsla) -> Div {
    div()
        .flex_none()
        .px(NOTE_TAG_PADDING)
        .rounded_full()
        .bg(color.opacity(0.08))
        .text_color(color)
        .child(label)
}

pub(super) fn note_tags_that_fit(
    tags: &[String],
    mut remaining: Pixels,
    measure: impl Fn(&str) -> Pixels,
) -> (usize, Option<String>) {
    let mut fit = (0, None);
    for (i, tag) in tags.iter().enumerate() {
        let overflow = format!("+{}", tags.len() - i);
        if NOTE_DETAIL_GAP + measure(&overflow) <= remaining {
            fit = (i, Some(overflow));
        }
        remaining -= NOTE_DETAIL_GAP + NOTE_TAG_PADDING * 2. + measure(&single_line(tag));
        if remaining < px(0.) {
            return fit;
        }
    }
    (tags.len(), None)
}

fn note_row(item: &NoteSummary, width: Pixels, colors: Palette, window: &Window) -> Div {
    let preview = item
        .note
        .description
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&item.excerpt);
    let padding = px(13.);
    let details_font = font(PROSE);
    let details_size = px(12.);
    let measure = |s: &str| {
        window
            .text_system()
            .shape_line(
                s.to_owned().into(),
                details_size,
                &[TextRun {
                    len: s.len(),
                    font: details_font.clone(),
                    ..Default::default()
                }],
                None,
            )
            .width()
            .ceil()
    };
    let time = note_time(&item.note, Timestamp::now(), |_| false);
    let gap = NOTE_DETAIL_GAP;
    let mut remaining = width - padding * 2. - px(1.) - measure(&time);
    let mut details = div()
        .flex()
        .h(px(19.))
        .min_h(px(16.))
        .gap(gap)
        .w_full()
        .items_center()
        .font(details_font.clone())
        .text_size(details_size)
        .line_height(px(16.))
        .whitespace_nowrap()
        .overflow_hidden()
        .child(
            div()
                .flex_none()
                .text_color(rgb(colors.heading))
                .child(time),
        );
    if item.total > 0 {
        let bar_space = NOTE_PROGRESS_WIDTH + gap;
        let long = format!("{} of {}", item.done, item.total);
        let long_space = measure(&long) + gap;
        let (count, count_space) = if long_space + bar_space <= remaining {
            (long, long_space)
        } else {
            let short = format!("{}/{}", item.done, item.total);
            let short_space = measure(&short) + gap;
            if short_space + bar_space <= remaining || long_space > remaining {
                (short, short_space)
            } else {
                (long, long_space)
            }
        };
        if count_space <= remaining {
            remaining -= count_space;
            if bar_space <= remaining {
                remaining -= bar_space;
                details = details.child(note_progress(item.done, item.total, colors));
            }
            details = details.child(div().flex_none().child(count));
        }
    }
    let tags = &item.note.tags;
    let (shown, overflow) = note_tags_that_fit(tags, remaining, measure);
    details = details
        .children(
            tags[..shown]
                .iter()
                .map(|tag| note_tag(single_line(tag).into_owned(), tag_color(tag, colors))),
        )
        .children(
            overflow.map(|label| div().flex_none().text_color(rgb(colors.muted)).child(label)),
        );
    div()
        .h(px(94.))
        .w_full()
        .px(padding)
        .pt(px(15.))
        .overflow_hidden()
        .flex()
        .flex_col()
        .gap(px(3.))
        .border_b_1()
        .border_color(rgb(colors.marker).opacity(0.20))
        .font(details_font)
        .text_color(rgb(colors.text))
        .child(
            div()
                .w_full()
                .flex_none()
                .text_size(px(14.))
                .line_height(px(19.))
                .font_weight(FontWeight::SEMIBOLD)
                .line_clamp(2)
                .text_ellipsis()
                .child(if is_template(&item.note.path) {
                    super::templates::template_name(&item.note.path)
                } else {
                    single_line(&item.note.name).into_owned()
                }),
        )
        .child(details)
        .child(
            div()
                .w_full()
                .flex_none()
                .text_size(px(13.))
                .line_height(px(17.))
                .text_color(rgb(colors.muted))
                .truncate()
                .child(single_line(preview).into_owned()),
        )
}
