use super::*;
use crate::VimEvent;
use gpui::{KeyDownEvent, Keystroke};

mod commands;
mod motion;
mod search;

#[derive(Default)]
pub(super) struct Vim {
    mode: Mode,
    blur: Option<gpui::Subscription>,
    pending: String,
    prompt: Option<String>,
    message: Option<String>,
    find: Option<(char, char)>,
    search: search::Search,
    last: Option<Repeat>,
}

#[derive(Default)]
enum Mode {
    #[default]
    Off,
    Normal,
    Visual {
        anchor: usize,
        head: usize,
        lines: bool,
    },
    Insert {
        repeat: Repeat,
        caret: usize,
    },
}

#[derive(Clone, Default)]
struct Repeat {
    keys: String,
    inserted: String,
}

impl Vim {
    pub(super) fn reset_mode(&mut self) {
        if !matches!(self.mode, Mode::Off) {
            self.mode = Mode::Normal;
        }
        self.cancel_pending();
    }

    pub(super) fn cancel_pending(&mut self) {
        self.pending.clear();
        self.prompt = None;
        self.message = None;
        if matches!(self.mode, Mode::Visual { .. }) {
            self.mode = Mode::Normal;
        }
    }

    pub(super) fn record_insert(&mut self, changes: &[Change<'_>], head: usize) {
        let Mode::Insert { repeat, caret } = &mut self.mode else {
            return;
        };
        if let [change] = changes
            && change.range.end == *caret
            && let Some(start) = repeat.inserted.len().checked_sub(change.range.len())
            && repeat.inserted.is_char_boundary(start)
        {
            repeat.inserted.truncate(start);
            repeat.inserted.push_str(change.text);
        } else {
            repeat.keys.clear();
        }
        *caret = head;
    }
}

impl Editor {
    pub fn set_vim(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if enabled == self.vim_enabled() {
            return;
        }
        if let Err(error) = self.commit_composition() {
            self.report(Err(error), cx);
            return;
        }
        self.vim = Vim {
            mode: if enabled { Mode::Normal } else { Mode::Off },
            ..Vim::default()
        };
        if let Ok(history) = self.vault.history() {
            history.break_group();
        }
        cx.notify();
    }

    pub fn vim_enabled(&self) -> bool {
        !matches!(self.vim.mode, Mode::Off)
    }

    pub(crate) fn vim_modal(&self) -> bool {
        matches!(self.vim.mode, Mode::Normal | Mode::Visual { .. })
    }

    pub(crate) fn vim_line_numbers(&self) -> bool {
        self.vim
            .prompt
            .as_deref()
            .is_some_and(|s| s.starts_with(':'))
    }

    pub fn vim_status(&self) -> Option<String> {
        let label = match self.vim.mode {
            Mode::Off => return None,
            Mode::Normal => "NORMAL",
            Mode::Insert { .. } => "INSERT",
            Mode::Visual { lines: true, .. } => "V-LINE",
            Mode::Visual { .. } => "VISUAL",
        };
        let suffix = self
            .vim
            .prompt
            .as_ref()
            .or(self.vim.message.as_ref())
            .unwrap_or(&self.vim.pending);
        Some(if suffix.is_empty() {
            label.to_owned()
        } else {
            format!("{label}  {suffix}")
        })
    }

    pub(crate) fn track_vim_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.vim_enabled() && self.vim.blur.is_none() {
            self.vim.blur = Some(cx.on_blur(&self.focus, window, |this, _, cx| {
                this.vim.pending.clear();
                this.vim.prompt = None;
                cx.notify();
            }));
        }
    }

    pub(super) fn vim_note_changed(&mut self) {
        self.vim.blur = None;
        self.vim.reset_mode();
    }

    pub(crate) fn vim_block(&self) -> Option<Range<usize>> {
        if !self.vim_modal() || !self.has_note() {
            return None;
        }
        let at = self.vim_cursor();
        Some(at..grapheme_step(self.text(), at, false))
    }

    fn vim_head(&self) -> usize {
        if let Mode::Visual { head, .. } = self.vim.mode {
            head
        } else {
            self.selection.head
        }
    }

    fn vim_cursor(&self) -> usize {
        let text = self.text();
        let floor = self.edit_start(text);
        floor
            + motion::normal(
                &text[floor..],
                self.vim_head().clamp(floor, text.len()) - floor,
            )
    }

    pub(super) fn vim_escape(&mut self, window: &Window, cx: &mut Context<Self>) {
        let result = self.leave_mode();
        self.text_changed(window);
        self.report(result, cx);
    }

    fn leave_mode(&mut self) -> io::Result<()> {
        let mut head = self.vim_head();
        if let Mode::Insert { repeat, .. } = std::mem::replace(&mut self.vim.mode, Mode::Normal) {
            if !repeat.keys.is_empty()
                && (!repeat.inserted.is_empty()
                    || repeat.keys.contains(['c', 'C', 's', 'S', 'o', 'O']))
            {
                self.vim.last = Some(repeat);
            }
            if head > self.edit_start(self.text()) && head > motion::line(self.text(), head).start {
                head = grapheme_step(self.text(), head, true);
            }
        }
        self.vim.cancel_pending();
        self.vertical_x = None;
        if self.has_note() {
            self.move_to(head, false)?;
        }
        Ok(())
    }

    pub(super) fn vim_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        if !self.vim_enabled() || key.modifiers.platform || key.modifiers.alt {
            return;
        }
        if !self.vim_modal() && !key.modifiers.control {
            return;
        }
        if self.composition.is_some() {
            return;
        }
        cx.stop_propagation();
        window.prevent_default();
        let result = self.vim_input(key, window, cx);
        self.text_changed(window);
        self.report(result, cx);
    }

    fn vim_input(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        let name = key.key.as_str();
        let ctrl = key.modifiers.control;
        if name == "escape" || ctrl && matches!(name, "[" | "c") {
            return self.leave_mode();
        }
        self.vim.message = None;
        if self.vim.prompt.is_some() {
            return self.prompt_key(key, cx);
        }
        if ctrl && name == "w" && self.vim_modal() {
            self.vim.pending = "^W".into();
            return Ok(());
        }
        let pane = self.vim.pending == "^W";
        if pane || ctrl && matches!(name, "h" | "j" | "k" | "l") {
            self.vim.pending.clear();
            if !pane
                && matches!(self.vim.mode, Mode::Normal)
                && self.selection.anchor == self.selection.head
            {
                let command =
                    tables::vim_command(self.text(), self.selection, name.chars().next().unwrap());
                if self.apply_table_command(command)? {
                    return Ok(());
                }
            }
            match name {
                "h" => cx.emit(VimEvent::PaneLeft),
                "l" => cx.emit(VimEvent::PaneRight),
                _ => (),
            }
            return Ok(());
        }
        if !self.has_note() {
            if name == ":" {
                self.vim.prompt = Some(":".into());
            }
            return Ok(());
        }
        if !self.vim_modal() {
            return Ok(());
        }
        if ctrl {
            let count = self
                .vim
                .pending
                .parse::<usize>()
                .unwrap_or(1)
                .clamp(1, 9999);
            self.vim.pending.clear();
            match name {
                "enter" if !key.modifiers.shift && matches!(self.vim.mode, Mode::Normal) => {
                    let cursor = self.vim_cursor();
                    if let Some(link) = crate::source::lines(self.text())
                        .into_iter()
                        .flat_map(|line| line.links)
                        .find(|link| link.range.contains(&cursor))
                    {
                        cx.emit(crate::LinkClicked(link.destination));
                    }
                }
                "r" => self.vim_undo(true, count, window, cx),
                "d" | "u" | "f" | "b" => {
                    let rows =
                        self.geometry.page_rows() / if matches!(name, "d" | "u") { 2 } else { 1 };
                    self.vim_vertical(matches!(name, "u" | "b"), rows.max(1) * count, false)?;
                }
                _ => (),
            }
            return Ok(());
        }
        let ch = match name {
            "up" => 'k',
            "down" | "enter" => 'j',
            "left" | "backspace" => 'h',
            "right" => 'l',
            "delete" => 'x',
            "home" => '0',
            "end" => '$',
            "tab" if matches!(self.vim.mode, Mode::Visual { .. }) => {
                if key.modifiers.shift {
                    '<'
                } else {
                    '>'
                }
            }
            _ => match character(key) {
                Some(c) => c,
                None => {
                    self.vim.pending.clear();
                    return Ok(());
                }
            },
        };
        if self.selection.anchor != self.selection.head && matches!(self.vim.mode, Mode::Normal) {
            let range = selection_range(self.selection);
            let end = grapheme_step(self.text(), range.end, true);
            let (anchor, head) = if self.selection.head > self.selection.anchor {
                (range.start, end)
            } else {
                (end, range.start)
            };
            self.vim.mode = Mode::Visual {
                anchor,
                head,
                lines: false,
            };
        }
        self.vim.pending.push(ch);
        let keys = std::mem::take(&mut self.vim.pending);
        let Some(command) = Command::parse(&keys, matches!(self.vim.mode, Mode::Visual { .. }))
        else {
            if keys.len() < 32 {
                self.vim.pending = keys;
            }
            return Ok(());
        };
        if command.key == '.' && command.argument.is_none() && command.operator.is_none() {
            if let Some(last) = self.vim.last.clone() {
                let repeat = if command.count > 0 {
                    format!(
                        "{}{}",
                        command.count,
                        last.keys.trim_start_matches(|c: char| c.is_ascii_digit())
                    )
                } else {
                    last.keys
                };
                if let Some(command) = Command::parse(&repeat, false) {
                    self.execute(command, Some(&last.inserted), window, cx)?;
                }
            }
            return Ok(());
        }
        let revision = self.revision;
        self.execute(command, None, window, cx)?;
        if let Mode::Insert { repeat, .. } = &mut self.vim.mode {
            repeat.keys = keys;
        } else if revision != self.revision && command.key != 'u' {
            self.vim.last = Some(Repeat {
                keys,
                inserted: String::new(),
            });
        }
        Ok(())
    }

    fn vim_undo(&mut self, redo: bool, count: usize, window: &Window, cx: &mut Context<Self>) {
        self.vim.reset_mode();
        for _ in 0..count {
            let revision = self.revision;
            self.undo_or_redo(redo, window, cx);
            if self.revision == revision {
                break;
            }
        }
        if self.selection.anchor != self.selection.head {
            let result = self.move_to(selection_range(self.selection).start, false);
            self.report(result, cx);
        }
    }
}

fn character(key: &Keystroke) -> Option<char> {
    if key.key == "space" {
        return Some(' ');
    }
    let text = key.key_char.as_deref().unwrap_or(&key.key);
    let mut chars = text.chars();
    let ch = chars.next()?;
    if chars.next().is_some() || ch.is_control() {
        return None;
    }
    Some(if key.modifiers.shift {
        ch.to_ascii_uppercase()
    } else {
        ch
    })
}

#[derive(Clone, Copy, Default)]
struct Command {
    count: usize,
    operator: Option<char>,
    key: char,
    argument: Option<char>,
}

impl Command {
    fn parse(keys: &str, visual: bool) -> Option<Self> {
        let mut keys = keys.chars().peekable();
        let mut command = Self::default();
        loop {
            let mut count = 0usize;
            while let Some(digit) = keys.peek().and_then(|c| c.to_digit(10)) {
                if digit == 0 && count == 0 {
                    break;
                }
                keys.next();
                count = (count * 10 + digit as usize).min(9999);
            }
            if count > 0 {
                command.count = (command.count.max(1) * count).min(9999);
            }
            let ch = keys.next()?;
            if !visual && command.operator.is_none() && matches!(ch, 'd' | 'c' | 'y' | '>' | '<') {
                command.operator = Some(ch);
                continue;
            }
            command.key = ch;
            if matches!(ch, 'g' | 'f' | 'F' | 't' | 'T' | 'r')
                || matches!(ch, 'a' | 'i') && (visual || command.operator.is_some())
            {
                command.argument = Some(keys.next()?);
            }
            return Some(command);
        }
    }
}
