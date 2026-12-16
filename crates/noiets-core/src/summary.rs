use std::{fs, io, path::Path};

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use crate::{Note, frontmatter_range, metadata};

#[derive(Clone, Debug)]
pub struct NoteSummary {
    pub note: Note,
    pub excerpt: String,
    pub done: usize,
    pub total: usize,
    pub body: String,
}

impl NoteSummary {
    pub(crate) fn extract(path: &Path, text: &str, attrs: &fs::Metadata) -> io::Result<Self> {
        Ok(Self::new(metadata::extract(path, text, attrs)?, text))
    }

    pub fn with_text(&self, text: &str) -> Self {
        let note = metadata::from_text(
            &self.note.path,
            text,
            self.note.created_at,
            self.note.updated_at,
        );
        Self::new(note, text)
    }

    fn new(note: Note, text: &str) -> Self {
        let body = &text[frontmatter_range(text).map_or(0, |range| range.end)..];
        let (excerpt, done, total) = describe(body, &note.name);
        Self {
            note,
            excerpt,
            done,
            total,
            body: body.to_owned(),
        }
    }
}

fn describe(body: &str, name: &str) -> (String, usize, usize) {
    let mut plain = String::new();
    let mut done = 0;
    let mut total = 0;
    let mut in_code = false;
    let mut first_heading = true;
    let mut compare_heading = false;
    let options =
        Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES;
    for event in Parser::new_ext(body, options) {
        match event {
            Event::TaskListMarker(checked) => {
                total += 1;
                done += usize::from(checked);
            }
            Event::Start(Tag::CodeBlock(_)) => in_code = true,
            Event::End(TagEnd::CodeBlock) => {
                in_code = false;
                plain.push(' ');
            }
            Event::Start(Tag::Heading { .. }) => {
                compare_heading = first_heading && plain.trim().is_empty();
            }
            Event::End(TagEnd::Heading(_)) => {
                if compare_heading && plain.split_whitespace().eq(name.split_whitespace()) {
                    plain.clear();
                }
                first_heading = false;
                plain.push(' ');
            }
            Event::Text(text) | Event::Code(text) if !in_code => plain.push_str(&text),
            Event::Start(Tag::Item | Tag::TableCell)
            | Event::End(TagEnd::Paragraph | TagEnd::Item | TagEnd::TableCell)
            | Event::HardBreak
            | Event::SoftBreak
            | Event::Rule => plain.push(' '),
            _ => {}
        }
    }
    let mut words = plain.split_whitespace();
    let mut excerpt = words.next().unwrap_or_default().to_owned();
    for word in words {
        excerpt.push(' ');
        excerpt.push_str(word);
    }
    (excerpt, done, total)
}
