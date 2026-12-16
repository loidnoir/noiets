use super::*;

fn ending(text: &str) -> &'static str {
    if text
        .split_once('\n')
        .is_some_and(|(left, _)| left.ends_with('\r'))
    {
        "\r\n"
    } else {
        "\n"
    }
}

fn through_line(text: &str, at: usize) -> usize {
    let end = motion::line(text, at).end;
    grapheme_step(text, end, false)
}

fn line_range(text: &str, at: usize, count: usize) -> Range<usize> {
    let start = motion::line(text, at).start;
    let end = text[start..]
        .match_indices('\n')
        .nth(count - 1)
        .map_or(text.len(), |(i, _)| start + i + 1);
    start..end
}

fn after(text: &str, at: usize, count: usize) -> usize {
    let line = motion::line(text, at);
    text[at..line.end]
        .grapheme_indices(true)
        .nth(count)
        .map_or(line.end, |(n, _)| at + n)
}

impl Editor {
    pub(super) fn execute(
        &mut self,
        cmd: Command,
        replay: Option<&str>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        let key = cmd.key;
        let count = cmd.count.max(1);
        if matches!(self.vim.mode, Mode::Normal)
            && cmd.operator.is_none()
            && matches!(key, 'j' | 'k')
        {
            return self.vim_vertical(key == 'k', count, true);
        }
        if !matches!(key, 'j' | 'k') {
            self.vertical_x = None;
        }
        let at = self.vim_cursor();
        let visual = matches!(self.vim.mode, Mode::Visual { .. });
        if self.unterminated_header_end(at)
            && self.edit_start(self.text()) == at
            && !matches!(
                key,
                'i' | 'a' | 'I' | 'A' | 'o' | 'O' | 'p' | 'P' | 'u' | ':'
            )
        {
            return Ok(());
        }
        if !visual && matches!(key, 'i' | 'a' | 'A' | 'I' | 'o' | 'O') && cmd.operator.is_none() {
            let text = self.text();
            let line = motion::line(text, at);
            let start = match key {
                'I' => line.end - text[line.clone()].trim_start().len(),
                'A' | 'o' => line.end,
                'O' => line.start,
                'a' => after(text, at, 1),
                _ => at,
            }
            .max(self.edit_start(text));
            let (prefix, suffix) = match key {
                'o' => (ending(text), ""),
                'O' => ("", ending(text)),
                _ => ("", ""),
            };
            return self.vim_insert(start..start, prefix, suffix, replay);
        }
        if let Some(operator) = cmd.operator
            && operator == key
        {
            return self.operate(
                operator,
                line_range(self.text(), at, count),
                true,
                replay,
                cx,
            );
        }
        if matches!(key, 'i' | 'a')
            && let Some(arg) = cmd.argument
        {
            let text = self.text();
            let floor = self.edit_start(text);
            if let Some(range) = motion::object(&text[floor..], at - floor, arg, key == 'a', count)
            {
                let range = range.start + floor..range.end + floor;
                if let Some(op) = cmd.operator {
                    return self.operate(op, range, false, replay, cx);
                }
                if !range.is_empty() {
                    let head = grapheme_step(text, range.end, true);
                    self.vim.mode = Mode::Visual {
                        anchor: range.start,
                        head,
                        lines: false,
                    };
                    self.vim_move(head)?;
                }
            }
            return Ok(());
        }
        if key == 'g' && cmd.argument != Some('g') {
            return Ok(());
        }
        if matches!(
            key,
            'h' | 'l'
                | 'j'
                | 'k'
                | 'w'
                | 'W'
                | 'b'
                | 'B'
                | 'e'
                | 'E'
                | '0'
                | '^'
                | '$'
                | 'g'
                | 'G'
                | '{'
                | '}'
                | '%'
                | 'f'
                | 'F'
                | 't'
                | 'T'
                | ';'
                | ','
                | ' '
        ) {
            return self.vim_motion(cmd, at, replay, cx);
        }
        if cmd.operator.is_some() {
            return Ok(());
        }
        if (visual || self.selection.anchor != self.selection.head)
            && matches!(key, 'd' | 'x' | 'y' | 'c' | 's' | '>' | '<' | '~')
        {
            let lines = matches!(self.vim.mode, Mode::Visual { lines: true, .. });
            let op = match key {
                'x' => 'd',
                's' => 'c',
                other => other,
            };
            return self.operate(op, selection_range(self.selection), lines, replay, cx);
        }
        match key {
            'v' | 'V' => {
                let lines = key == 'V';
                let anchor = match self.vim.mode {
                    Mode::Visual { lines: was, .. } if was == lines => return self.leave_mode(),
                    Mode::Visual { anchor, .. } => anchor,
                    _ => at,
                };
                self.vim.mode = Mode::Visual {
                    anchor,
                    head: at,
                    lines,
                };
                self.vim_move(at)
            }
            'o' if visual => {
                if let Mode::Visual { anchor, head, .. } = &mut self.vim.mode {
                    std::mem::swap(anchor, head);
                }
                self.vim_move(self.vim_head())
            }
            'x' | 'X' | 's' | '~' | 'D' | 'C' | 'Y' | 'S' => {
                let text = self.text();
                let range = match key {
                    'D' | 'C' => {
                        let end = line_range(text, at, count).end;
                        let end = if text[at..end].ends_with('\n') {
                            grapheme_step(text, end, true)
                        } else {
                            end
                        };
                        at..end
                    }
                    'X' => {
                        text[motion::line(text, at).start..at]
                            .graphemes(true)
                            .rev()
                            .take(count)
                            .fold(at, |i, g| i - g.len())..at
                    }
                    'Y' | 'S' => line_range(text, at, count),
                    _ => at..after(text, at, count),
                };
                let op = match key {
                    'S' | 's' | 'C' => 'c',
                    'Y' => 'y',
                    '~' => '~',
                    _ => 'd',
                };
                self.operate(op, range, matches!(key, 'S' | 'Y'), replay, cx)
            }
            'r' => {
                let range = if visual {
                    selection_range(self.selection)
                } else {
                    at..after(self.text(), at, count)
                };
                let ch = cmd.argument.unwrap();
                let source = &self.text()[range.clone()];
                if !visual && source.graphemes(true).count() < count {
                    return Ok(());
                }
                let mut replacement = String::new();
                for g in source.graphemes(true) {
                    if g.ends_with('\n') {
                        replacement.push_str(g);
                    } else {
                        replacement.push(ch);
                    }
                }
                let caret = range.start + grapheme_step(&replacement, replacement.len(), true);
                self.vim_replace(range, &replacement, caret)
            }
            'J' => {
                let range = line_range(self.text(), at, count.max(2));
                let source = self.text()[range.clone()]
                    .strip_suffix('\n')
                    .unwrap_or(&self.text()[range.clone()])
                    .trim_end_matches('\r');
                let mut lines = source.lines();
                let mut joined = lines.next().unwrap_or_default().to_owned();
                let caret = range.start + joined.len();
                for line in lines {
                    if !joined.ends_with(char::is_whitespace) && !line.trim_start().is_empty() {
                        joined.push(' ');
                    }
                    joined.push_str(line.trim_start());
                }
                self.vim_replace(range.start..range.start + source.len(), &joined, caret)
            }
            'p' | 'P' => self.vim_paste(key == 'P', count, cx),
            'u' => {
                self.vim_undo(false, count, window, cx);
                Ok(())
            }
            ':' | '/' | '?' => {
                self.vim.prompt = Some(key.to_string());
                Ok(())
            }
            '*' | '#' | 'n' | 'N' => self.search_next(key, count),
            _ => Ok(()),
        }
    }

    fn vim_motion(
        &mut self,
        cmd: Command,
        at: usize,
        replay: Option<&str>,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        let mut key = cmd.key;
        let count = cmd.count.max(1);
        if matches!(key, 'j' | 'k') && cmd.operator.is_none() {
            return self.vim_vertical(key == 'k', count, false);
        }
        let text = self.vault.text().unwrap_or_default();
        let floor = self.edit_start(text);
        let body = &text[floor..];
        let local = at - floor;
        if key == ' ' {
            key = 'l';
        }
        if cmd.operator == Some('c')
            && matches!(key, 'w' | 'W')
            && !text[at..].starts_with(char::is_whitespace)
        {
            let Some(first) = motion::object(body, local, key, false, 1) else {
                return Ok(());
            };
            let mut end = first.end;
            if count > 1 {
                let last = grapheme_step(body, end, true);
                let end_key = if key == 'w' { 'e' } else { 'E' };
                if let Some(target) = motion::target(body, last, end_key, count - 1) {
                    end = after(body, target, 1);
                }
            }
            return self.operate('c', at..floor + end, false, replay, cx);
        }
        let target = match key {
            'f' | 't' | 'F' | 'T' => {
                let ch = cmd.argument.unwrap();
                self.vim.find = Some((key, ch));
                motion::find(body, local, key, ch, count)
            }
            ';' | ',' => {
                let Some((mut find, ch)) = self.vim.find else {
                    return Ok(());
                };
                if key == ',' {
                    find = if find.is_uppercase() {
                        find.to_ascii_lowercase()
                    } else {
                        find.to_ascii_uppercase()
                    };
                }
                key = find;
                let offset = match find {
                    't' => grapheme_step(body, local, false),
                    'T' => grapheme_step(body, local, true),
                    _ => local,
                };
                motion::find(body, offset, find, ch, count)
            }
            'l' if cmd.operator.is_some() => Some(after(body, local, count)),
            'j' => {
                let next = line_range(body, local, count).end;
                (next < body.len()).then_some(next)
            }
            'k' => {
                let start = motion::line(body, local).start;
                (start > 0).then(|| {
                    body[..start]
                        .match_indices('\n')
                        .rev()
                        .nth(count)
                        .map_or(0, |(i, _)| i + 1)
                })
            }
            'g' => motion::target(body, local, 'G', count),
            'G' => motion::target(body, local, key, cmd.count),
            _ => motion::target(body, local, key, count),
        };
        let Some(target) = target.map(|t| t + floor) else {
            return Ok(());
        };
        if let Some(operator) = cmd.operator {
            let linewise = matches!(key, 'j' | 'k' | 'g' | 'G');
            let mut range = at.min(target)..at.max(target);
            if linewise {
                range = motion::line(text, range.start).start..through_line(text, range.end);
            } else if matches!(key, 'e' | 'E' | '$' | 'f' | 't' | '%') {
                range.end = after(text, range.end, 1);
            } else if matches!(key, 'w' | 'W') && target > at {
                let last = motion::line(text, target).start;
                if last > at && text[last..target].trim().is_empty() {
                    range.end = grapheme_step(text, last, true);
                }
            }
            self.operate(operator, range, linewise, replay, cx)
        } else {
            self.vim_move(target)
        }
    }

    pub(super) fn vim_vertical(
        &mut self,
        backwards: bool,
        count: usize,
        navigate_header: bool,
    ) -> io::Result<()> {
        let at = self.vim_cursor();
        let mut step = if backwards {
            -(count as isize)
        } else {
            count as isize
        };
        while step != 0 && self.geometry.matches_text(self.text()) {
            if let Some((mut head, x, wrap_end)) = self.geometry.vertical_target_with_affinity(
                at,
                self.wrap_end,
                step,
                self.vertical_x,
            ) {
                if wrap_end {
                    head = grapheme_step(self.text(), head, true);
                }
                if navigate_header && head < self.edit_start(self.text()) {
                    self.move_to(motion::normal(self.text(), head), false)?;
                } else if navigate_header && self.unterminated_header_end(head) {
                    self.move_to(head, false)?;
                } else {
                    self.vim_move(head)?;
                }
                self.vertical_x = Some(x);
                break;
            }
            step -= step.signum();
        }
        Ok(())
    }

    pub(super) fn vim_move(&mut self, head: usize) -> io::Result<()> {
        let text = self.text();
        let floor = self.edit_start(text);
        let head = floor + motion::normal(&text[floor..], head.clamp(floor, text.len()) - floor);
        if let Mode::Visual { anchor, lines, .. } = self.vim.mode {
            let mut range = anchor.min(head)..anchor.max(head);
            if lines {
                range =
                    motion::line(text, range.start).start.max(floor)..through_line(text, range.end);
            } else {
                range.end = grapheme_step(text, range.end, false);
            }
            let selection = if anchor <= head {
                Selection {
                    anchor: range.start,
                    head: range.end,
                }
            } else {
                Selection {
                    anchor: range.end,
                    head: range.start,
                }
            };
            self.set_selection(selection)?;
            self.vim.mode = Mode::Visual {
                anchor,
                head,
                lines,
            };
            Ok(())
        } else {
            self.move_to(head, false)
        }
    }

    fn operate(
        &mut self,
        op: char,
        mut range: Range<usize>,
        linewise: bool,
        replay: Option<&str>,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        let floor = self.edit_start(self.text());
        range.start = range.start.max(floor);
        if range.start > range.end || range.is_empty() && op != 'c' && !linewise {
            return Ok(());
        }
        self.vim.reset_mode();
        if matches!(op, '>' | '<') {
            let selection = Selection {
                anchor: range.start,
                head: range.end,
            };
            let (changes, _, _) = line_indent(self.text(), floor, selection, op == '<', false);
            let start = motion::line(self.text(), range.start).start;
            self.apply(EditKind::Command, &changes, Selection::caret(start))?;
            let first = motion::target(self.text(), start, '^', 1).unwrap_or(start);
            return self.vim_move(first);
        }
        let text = self.text();
        if op == '~' {
            let mut replacement = String::new();
            for ch in text[range.clone()].chars() {
                if ch.is_uppercase() {
                    replacement.extend(ch.to_lowercase());
                } else {
                    replacement.extend(ch.to_uppercase());
                }
            }
            let caret = range.start + replacement.len();
            return self.vim_replace(range, &replacement, caret);
        }
        let mut register = text[range.clone()].to_owned();
        if linewise && !register.ends_with('\n') {
            register.push_str(ending(text));
        }
        if !register.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(register));
        }
        if op == 'y' {
            return self.vim_move(range.start);
        }
        if linewise {
            if op == 'c' && text[range.clone()].ends_with('\n') {
                range.end = grapheme_step(text, range.end, true);
            } else if op == 'd'
                && range.end == text.len()
                && !text.ends_with('\n')
                && range.start > floor
            {
                range.start = grapheme_step(text, range.start, true).max(floor);
            }
        }
        if op == 'c' {
            return self.vim_insert(range, "", "", replay);
        }
        let start = range.start;
        self.vim_replace(range, "", start)
    }

    fn vim_replace(&mut self, range: Range<usize>, value: &str, head: usize) -> io::Result<()> {
        self.vim.reset_mode();
        self.apply(
            EditKind::Command,
            &[Change { range, text: value }],
            Selection::caret(head),
        )?;
        self.vim_move(self.selection.head)
    }

    fn vim_insert(
        &mut self,
        range: Range<usize>,
        prefix: &str,
        suffix: &str,
        replay: Option<&str>,
    ) -> io::Result<()> {
        let value = format!("{prefix}{}{suffix}", replay.unwrap_or_default());
        let start = range.start;
        if value.is_empty() && range.is_empty() {
            self.move_to(start, false)?;
        } else {
            let separator = self.body_separator(&range, &value);
            let value = format!("{separator}{value}");
            self.apply(
                EditKind::Command,
                &[Change {
                    range,
                    text: &value,
                }],
                Selection::caret(start + value.len() - suffix.len()),
            )?;
        }
        self.vim.mode = Mode::Insert {
            repeat: Repeat::default(),
            caret: self.selection.head,
        };
        if replay.is_some() {
            self.leave_mode()?;
        }
        Ok(())
    }

    fn vim_paste(&mut self, before: bool, count: usize, cx: &mut Context<Self>) -> io::Result<()> {
        let Some(value) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return Ok(());
        };
        if value.is_empty() || value.len().saturating_mul(count) > 16 * 1024 * 1024 {
            return Ok(());
        }
        let text = self.text();
        let at = self.vim_cursor();
        let mut range = selection_range(self.selection);
        let mut value = value.repeat(count);
        let mut caret;
        if self.unterminated_header_end(at) && self.edit_start(text) == at {
            range = at..at;
            caret = at;
        } else if range.is_empty() && value.ends_with('\n') {
            let line = motion::line(text, at);
            let start = if before {
                line.start
            } else {
                through_line(text, at)
            };
            range = start..start;
            caret = start;
            if !before && line.end == text.len() {
                value.truncate(grapheme_step(&value, value.len(), true));
                value.insert_str(0, ending(text));
                caret += ending(text).len();
            }
        } else {
            if range.is_empty() {
                let start = if before { at } else { after(text, at, 1) };
                range = start..start;
            }
            caret = range.start + grapheme_step(&value, value.len(), true);
        }
        let separator = self.body_separator(&range, &value);
        if !separator.is_empty() {
            value.insert_str(0, separator);
            caret += separator.len();
        }
        self.vim_replace(range, &value, caret)
    }
}
