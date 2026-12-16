use super::*;

#[derive(Default)]
pub(super) struct Search {
    query: String,
    backwards: bool,
    word: bool,
}

impl Editor {
    pub(super) fn prompt_key(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> io::Result<()> {
        let mut prompt = self.vim.prompt.take().unwrap();
        match key.key.as_str() {
            "enter" => {
                let command = &prompt[1..];
                if prompt.starts_with(':') {
                    let command = command.trim();
                    match command {
                        "w" | "write" => {
                            self.save(cx);
                        }
                        "q" | "quit" => cx.emit(VimEvent::Quit),
                        "wq" | "x" => {
                            if self.save(cx) && self.status.is_none() {
                                cx.emit(VimEvent::Quit);
                            }
                        }
                        "" => (),
                        _ => {
                            if let Ok(row) = command.parse::<usize>()
                                && self.has_note()
                            {
                                let text = self.text();
                                let floor = self.edit_start(text);
                                let at = if let Some(range) = self.geometry.numbered_row(text, row)
                                {
                                    if range.start == 0 || text[..range.start].ends_with('\n') {
                                        motion::first_nonblank(text, range)
                                    } else {
                                        range.start
                                    }
                                } else {
                                    floor
                                        + motion::target(&text[floor..], 0, 'G', row.max(1))
                                            .unwrap_or(0)
                                };
                                if matches!(self.vim.mode, Mode::Normal)
                                    && self.unterminated_header_end(at)
                                {
                                    self.move_to(at, false)?;
                                } else {
                                    self.vim_move(at)?;
                                }
                            } else {
                                self.vim.message = Some(format!("Unknown: {command}"));
                            }
                        }
                    }
                } else if self.has_note() {
                    if !command.is_empty() {
                        self.vim.search.query = command.into();
                        self.vim.search.word = false;
                    }
                    self.vim.search.backwards = prompt.starts_with('?');
                    self.search_next('n', 1)?;
                }
                return Ok(());
            }
            "backspace" => {
                prompt.truncate(grapheme_step(&prompt, prompt.len(), true));
                if prompt.is_empty() {
                    return Ok(());
                }
            }
            _ if key.modifiers.control => (),
            _ => {
                if let Some(ch) = character(key) {
                    prompt.push(ch);
                }
            }
        }
        self.vim.prompt = Some(prompt);
        Ok(())
    }

    pub(super) fn search_next(&mut self, key: char, count: usize) -> io::Result<()> {
        let at = self.vim_cursor();
        let floor = self.edit_start(self.text());
        if matches!(key, '*' | '#') {
            let body = &self.text()[floor..];
            let Some(word) = motion::object(body, at - floor, 'w', false, 1) else {
                return Ok(());
            };
            if body[word.clone()].trim().is_empty() {
                return Ok(());
            }
            self.vim.search = Search {
                query: body[word].to_owned(),
                backwards: key == '#',
                word: true,
            };
        }
        let search = &self.vim.search;
        if search.query.is_empty() {
            return Ok(());
        }
        let body = &self.text()[floor..];
        let matches = body
            .match_indices(&search.query)
            .filter(|(i, _)| {
                if !search.word {
                    return true;
                }
                let word = |ch: char| ch.is_alphanumeric() || ch == '_';
                !body[..*i].chars().next_back().is_some_and(word)
                    && !body[*i + search.query.len()..]
                        .chars()
                        .next()
                        .is_some_and(word)
            })
            .map(|(i, _)| i + floor)
            .collect::<Vec<_>>();
        if matches.is_empty() {
            self.vim.message = Some("No match".into());
            return Ok(());
        }
        let n = matches.len();
        let index = if search.backwards != (key == 'N') {
            (matches.partition_point(|&i| i < at) + n - count % n) % n
        } else {
            (matches.partition_point(|&i| i <= at) + count - 1) % n
        };
        self.vim_move(matches[index])?;
        self.vim.message = Some(format!("{}/{n}", index + 1));
        Ok(())
    }
}
