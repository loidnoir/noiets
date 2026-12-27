use std::{
    collections::{BTreeMap, HashSet},
    fmt::Write,
    ops::Range,
};

use noiets_core::{Vault, frontmatter_range, frontmatter_tags};

pub(super) struct Suggestions {
    pub range: Range<usize>,
    pub items: Vec<Item>,
}

pub(super) struct Item {
    pub label: String,
    quote: Option<char>,
}

const SPACE: [char; 2] = [' ', '\t'];

pub(super) fn suggestions(vault: &Vault, caret: usize) -> Option<Suggestions> {
    let text = vault.text()?;
    if !text.starts_with("---") && !text.starts_with("\u{feff}---") {
        return None;
    }
    let header = text.get(frontmatter_range(text)?)?;
    let line_start = header.get(..caret)?.rfind('\n')? + 1;
    let line = header[line_start..]
        .split('\n')
        .next()?
        .trim_end_matches('\r');
    let (span, quote) = item_at(line, caret - line_start)?;
    let range = (line_start + span.start)..(line_start + span.end);
    let quoted = usize::from(quote.is_some());
    let raw_prefix = header.get(range.start + quoted..caret)?;
    let prefix = match quote {
        Some(q) => read_tag(&format!("{q}{raw_prefix}{q}"))?,
        None => raw_prefix.to_owned(),
    }
    .to_lowercase();
    if prefix.trim().is_empty() {
        return None;
    }
    let original = frontmatter_tags(header);
    let mut marker = "noiets-tag-completion".to_owned();
    while original.contains(&marker) {
        marker.push('_');
    }
    let mut probe = header.to_owned();
    let placeholder = match quote {
        Some(q) => format!("{q}{marker}{q}"),
        None => marker.clone(),
    };
    probe.replace_range(range.clone(), &placeholder);
    let mut used = frontmatter_tags(&probe);
    used.swap_remove(used.iter().position(|tag| tag == &marker)?);
    let current = &header[range.clone()];
    used.push(match quote {
        Some(_) => read_tag(current)?,
        None => current.to_owned(),
    });
    let used: HashSet<_> = used.into_iter().map(|tag| tag.to_lowercase()).collect();

    let dirty: HashSet<_> = vault.dirty_notes().collect();
    let mut matches = BTreeMap::<String, String>::new();
    let mut add = |label: &str| {
        let key = label.to_lowercase();
        if key.starts_with(&prefix) && !used.contains(&key) {
            let spelling = matches.entry(key).or_insert_with(|| label.to_owned());
            if label < spelling.as_str() {
                *spelling = label.to_owned();
            }
        }
    };
    for summary in vault.summaries() {
        if !noiets_core::is_template(&summary.note.path)
            && !dirty.contains(summary.note.path.as_path())
        {
            summary.note.tags.iter().for_each(|tag| add(tag));
        }
    }
    for draft in dirty
        .into_iter()
        .filter(|path| Some(*path) != vault.current_path() && !noiets_core::is_template(path))
        .filter_map(|path| vault.draft_text(path))
    {
        frontmatter_tags(draft).iter().for_each(|tag| add(tag));
    }
    let items = matches
        .into_values()
        .map(|label| Item { label, quote })
        .collect::<Vec<_>>();
    (!items.is_empty()).then_some(Suggestions { range, items })
}

fn item_at(line: &str, caret: usize) -> Option<(Range<usize>, Option<char>)> {
    let trimmed = line.trim_start_matches(' ');
    let (mut rest, flow) = match trimmed.split_once(':') {
        Some((key, value))
            if matches!(key.trim_end_matches(SPACE), "tags" | "'tags'" | "\"tags\"") =>
        {
            (value.trim_start_matches(SPACE).strip_prefix('[')?, true)
        }
        _ => match trimmed
            .strip_prefix('-')
            .and_then(|rest| rest.strip_prefix(SPACE))
        {
            Some(block) => (block, false),
            None => (trimmed.strip_prefix(',').unwrap_or(trimmed), true),
        },
    };
    loop {
        let value = rest.trim_start_matches(SPACE);
        let start = line.len() - value.len();
        let quote = value.chars().next().filter(|c| matches!(c, '\'' | '"'));
        let len = match quote {
            Some(q) => quoted_len(value, q)?,
            None => plain_len(value, flow)?,
        };
        let tail = value[len..].trim_start_matches(SPACE);
        if !tail.is_empty() && !tail.starts_with('#') && !(flow && tail.starts_with([',', ']'])) {
            return None;
        }
        let quoted = usize::from(quote.is_some());
        if (start + quoted..=start + len - quoted).contains(&caret) {
            return Some((start..start + len, quote));
        }
        rest = tail.strip_prefix(',')?;
    }
}

fn quoted_len(value: &str, quote: char) -> Option<usize> {
    let mut chars = value[1..].char_indices().peekable();
    while let Some((index, c)) = chars.next() {
        if (quote == '"' && c == '\\')
            || (quote == '\'' && c == quote && chars.peek().is_some_and(|&(_, c)| c == quote))
        {
            chars.next()?;
        } else if c == quote {
            return Some(index + 2);
        }
    }
    None
}

fn plain_len(value: &str, flow: bool) -> Option<usize> {
    let mut spaced = true;
    let end = value.find(|c| {
        let delimiter = (c == '#' && spaced) || (flow && ",[]{}".contains(c));
        spaced = SPACE.contains(&c);
        delimiter
    });
    let plain = value[..end.unwrap_or(value.len())].trim_end_matches(SPACE);
    if plain.is_empty()
        || plain.starts_with([
            '&', '*', '!', '|', '>', '[', '{', '}', ']', ',', '%', '@', '`',
        ])
        || plain
            .strip_prefix(['-', '?'])
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(SPACE))
        || plain.match_indices(':').any(|(i, _)| {
            let rest = &plain[i + 1..];
            rest.is_empty() || rest.starts_with(SPACE)
        })
    {
        return None;
    }
    Some(plain.len())
}

fn read_tag(value: &str) -> Option<String> {
    let mut tags = frontmatter_tags(&format!("---\ntags: [{value}]\n---"));
    (tags.len() == 1).then(|| tags.pop().unwrap())
}

impl Item {
    pub(super) fn replacement(&self) -> String {
        let label = self.label.as_str();
        if self.quote.is_none()
            && label
                .chars()
                .all(|c| c.is_alphanumeric() || "_-./".contains(c))
            && read_tag(label).as_deref() == Some(label)
        {
            return label.to_owned();
        }
        let needs_escape = |c: char| {
            c.is_control()
                || matches!(
                    c,
                    '\u{2028}' | '\u{2029}' | '\u{feff}' | '\u{fffe}' | '\u{ffff}'
                )
        };
        if self.quote != Some('"') && !label.contains(|c| c != '\t' && needs_escape(c)) {
            return format!("'{}'", label.replace('\'', "''"));
        }
        let mut escaped = String::from("\"");
        for c in label.chars() {
            match c {
                '"' | '\\' => {
                    escaped.push('\\');
                    escaped.push(c);
                }
                c if needs_escape(c) => write!(escaped, "\\u{:04x}", u32::from(c)).unwrap(),
                c => escaped.push(c),
            }
        }
        escaped.push('"');
        escaped
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, io};

    use noiets_core::frontmatter_tags;
    use tempfile::tempdir;

    use super::*;

    fn edit_at(vault: &mut Vault, marked: &str) -> io::Result<usize> {
        let (left, right) = marked.split_once('¦').unwrap();
        vault.edit(&format!("{left}{right}"))?;
        Ok(left.len())
    }

    #[test]
    fn completes_a_flow_item_from_saved_tags_without_duplicates() -> io::Result<()> {
        let root = tempdir()?;
        let cache = tempdir()?;
        fs::write(root.path().join("Active.md"), "")?;
        fs::write(
            root.path().join("A.md"),
            "---\ntags: [Dataset, dataset_tools, DatasetOld, DATABASE]\n---\n",
        )?;
        fs::write(
            root.path().join("B.md"),
            "---\ntags: [dataset, DataSet_tools, datasetold]\n---\n",
        )?;
        let mut vault = Vault::with_cache(root.path(), cache.path())?;
        vault.open_note("Active.md")?;
        let caret = edit_at(
            &mut vault,
            "---\ntags: [perceptron, unreal_sdg, dataset_TOOLS, DATA¦]\n---\n",
        )?;
        let result = suggestions(&vault, caret).unwrap();
        assert_eq!(&vault.text().unwrap()[result.range], "DATA");
        assert_eq!(
            result
                .items
                .iter()
                .map(|item| item.label.as_str())
                .collect::<Vec<_>>(),
            ["DATABASE", "Dataset", "DatasetOld"]
        );

        let caret = edit_at(
            &mut vault,
            "---\ntags: [perceptron, datase¦tOld, dataset_TOOLS]\n---\n",
        )?;
        let result = suggestions(&vault, caret).unwrap();
        assert_eq!(&vault.text().unwrap()[result.range], "datasetOld");
        assert_eq!(result.items.len(), 1);
        assert_eq!(result.items[0].replacement(), "Dataset");
        Ok(())
    }

    #[test]
    fn a_new_tag_is_available_to_another_note_before_save() -> io::Result<()> {
        let root = tempdir()?;
        let cache = tempdir()?;
        let saved = "---\ntags: [new-old, brand-retired]\n---\n";
        fs::write(root.path().join("A.md"), saved)?;
        fs::write(root.path().join("B.md"), "")?;
        let mut vault = Vault::with_cache(root.path(), cache.path())?;
        vault.open_note("A.md")?;
        let caret = edit_at(&mut vault, "---\ntags: [brand¦-new]\n---\n")?;
        assert!(suggestions(&vault, caret).is_none());

        vault.open_note("B.md")?;
        let caret = edit_at(&mut vault, "---\ntags: [brand¦]\n---\n")?;
        let result = suggestions(&vault, caret).unwrap();
        assert_eq!(result.items.len(), 1);
        assert_eq!(result.items[0].label, "brand-new");
        assert_eq!(fs::read_to_string(root.path().join("A.md"))?, saved);
        let caret = edit_at(&mut vault, "---\ntags: [new-¦]\n---\n")?;
        assert!(suggestions(&vault, caret).is_none());
        Ok(())
    }

    #[test]
    fn preserves_yaml_around_utf8_and_escapes_the_replacement() -> io::Result<()> {
        let root = tempdir()?;
        let cache = tempdir()?;
        fs::write(
            root.path().join("Library.md"),
            "---\ntags: ['Élan, #it''s ready', 'true', '123', 'a\"b\\c', \"line\\nnext\"]\n---\n",
        )?;
        fs::write(root.path().join("Active.md"), "")?;
        let mut vault = Vault::with_cache(root.path(), cache.path())?;
        vault.open_note("Active.md")?;
        for (marked, before, after, label, replacement) in [
            (
                "\u{feff}---\r\nname: Café\r\ntags: [first,  'él¦old' , last] # à garder\r\n...\r\nbody\r\n",
                "\u{feff}---\r\nname: Café\r\ntags: [first,  ",
                " , last] # à garder\r\n...\r\nbody\r\n",
                "Élan, #it's ready",
                "'Élan, #it''s ready'",
            ),
            (
                "---\ntags: [first,\n  él¦   # keep\n]\n---\nbody",
                "---\ntags: [first,\n  ",
                "   # keep\n]\n---\nbody",
                "Élan, #it's ready",
                "'Élan, #it''s ready'",
            ),
            (
                "---\ntags:\n  - first\n  - él¦   # keep\n---\nbody",
                "---\ntags:\n  - first\n  - ",
                "   # keep\n---\nbody",
                "Élan, #it's ready",
                "'Élan, #it''s ready'",
            ),
            (
                "---\ntags: [tr¦]\n---\n",
                "---\ntags: [",
                "]\n---\n",
                "true",
                "'true'",
            ),
            (
                "---\ntags: [12¦]\n---\n",
                "---\ntags: [",
                "]\n---\n",
                "123",
                "'123'",
            ),
            (
                "---\ntags: [\"a\\\"¦old\"]\n---\n",
                "---\ntags: [",
                "]\n---\n",
                "a\"b\\c",
                "\"a\\\"b\\\\c\"",
            ),
            (
                "---\ntags: ['lin¦']\n---\n",
                "---\ntags: [",
                "]\n---\n",
                "line\nnext",
                "\"line\\u000anext\"",
            ),
        ] {
            let caret = edit_at(&mut vault, marked)?;
            let text = vault.text().unwrap();
            let result = suggestions(&vault, caret).unwrap_or_else(|| panic!("{marked}"));
            assert_eq!(result.items.len(), 1, "{marked}");
            let item = &result.items[0];
            assert_eq!(item.label, label);
            let actual_replacement = item.replacement();
            assert_eq!(actual_replacement, replacement);
            let mut edited = text.to_owned();
            edited.replace_range(result.range, &actual_replacement);
            assert_eq!(edited, format!("{before}{replacement}{after}"));
            assert!(frontmatter_tags(&edited).contains(&item.label), "{edited}");
        }
        Ok(())
    }

    #[test]
    fn only_completes_nonempty_top_level_tag_items() -> io::Result<()> {
        let root = tempdir()?;
        let cache = tempdir()?;
        fs::write(
            root.path().join("Library.md"),
            "---\ntags: [Dataset]\n---\n",
        )?;
        fs::write(root.path().join("Active.md"), "")?;
        let mut vault = Vault::with_cache(root.path(), cache.path())?;
        vault.open_note("Active.md")?;
        for marked in [
            "---\ntags: [¦]\n---\n",
            "---\ntags: [\"\\u0020¦\"]\n---\n",
            "---\ntags: [data ¦ ]\n---\n",
            "---\ntags: [DATASET¦]\n---\n",
            "---\ntags: [data] # data¦\n---\n",
            "---\ntags: # data¦\n  - first\n---\n",
            "---\ntags: data¦\n---\n",
            "---\ntags: [data¦: value]\n---\n",
            "---\ntags: [[data¦]]\n---\n",
            "---\nmeta:\n  tags: [data¦]\n---\n",
            "---\nmeta:\n  tags: [first,\n    data¦]\n---\n",
            "---\ntags: [first, # data¦\n  second]\n---\n",
            "---\ntags: [first,\n  second\n  data¦]\n---\n",
            "---\nmeta:\n  tags:\n    - data¦\n---\n",
            "---\nother:\n  - data¦\n---\n",
            "---\nexample: |\n  tags: [data¦]\n---\n",
            "---\ntags:\n  - data¦\n    continued\n---\n",
            "---\nname: Example\n---\ntags: [data¦]\n",
            "tags: [data¦]\n",
            "---\ntags: [data¦]\n",
        ] {
            let caret = edit_at(&mut vault, marked)?;
            assert!(suggestions(&vault, caret).is_none(), "{marked}");
        }
        let caret = edit_at(&mut vault, "---\ntags: [é¦]\n---\n")?;
        assert!(suggestions(&vault, caret - 1).is_none());
        assert!(suggestions(&vault, usize::MAX).is_none());
        Ok(())
    }
}
