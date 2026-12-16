use std::{collections::HashSet, ops::Range};

use jiff::civil::Date;
use yaml_edit::{Document, ScalarType, ScalarValue, YamlNode};

#[derive(Default)]
pub(crate) struct Frontmatter {
    pub(crate) name: Option<String>,
    pub(crate) description: Option<String>,
    pub(crate) tags: Vec<String>,
    pub(crate) date: Option<Date>,
}

pub(crate) fn header(markdown: &str) -> Option<&str> {
    header_bounds(markdown).map(|(yaml, _)| yaml)
}

pub fn frontmatter_range(markdown: &str) -> Option<Range<usize>> {
    header_bounds(markdown).map(|(_, end)| 0..end)
}

pub fn frontmatter_tags(markdown: &str) -> Vec<String> {
    header(markdown)
        .and_then(parse_yaml)
        .map(|fields| fields.tags)
        .unwrap_or_default()
}

fn header_bounds(markdown: &str) -> Option<(&str, usize)> {
    const WHITESPACE: [char; 4] = [' ', '\t', '\r', '\n'];
    let text = markdown.strip_prefix('\u{feff}').unwrap_or(markdown);
    let (first, rest) = text.split_once('\n')?;
    if first.trim_end_matches(WHITESPACE) != "---" {
        return None;
    }
    let mut end = 0;
    for line in rest.split_inclusive('\n') {
        if matches!(line.trim_end_matches(WHITESPACE), "---" | "...") {
            return Some((&rest[..end], markdown.len() - rest.len() + end + line.len()));
        }
        end += line.len();
    }
    None
}

pub(crate) fn parse_yaml(yaml: &str) -> Option<Frontmatter> {
    let mapping = yaml.parse::<Document>().ok()?.as_mapping()?;
    let mut keys = HashSet::new();
    for entry in mapping.entries() {
        let key = entry.key_node()?;
        let scalar = key.as_scalar()?;
        let name = scalar.as_string();
        if (name == "<<" && !scalar.is_quoted() && !scalar.is_block()) || !keys.insert(name) {
            return None;
        }
        entry.value_node()?;
    }
    let text_field = |key| mapping.get(key).as_ref().and_then(yaml_string);
    let tags = mapping
        .get("tags")
        .as_ref()
        .and_then(YamlNode::as_sequence)
        .map(|tags| tags.values().filter_map(|tag| yaml_string(&tag)).collect())
        .unwrap_or_default();
    Some(Frontmatter {
        name: text_field("name").filter(|name| !name.trim().is_empty()),
        description: text_field("description"),
        tags,
        date: mapping.get("date").as_ref().and_then(yaml_date),
    })
}

fn yaml_date(node: &YamlNode) -> Option<Date> {
    let scalar = node.as_scalar()?;
    if scalar.is_block() {
        return None;
    }
    let value = scalar.as_string();
    let text = value.trim();
    let (year, month, day) = match text.as_bytes() {
        [_, _, _, _, b'-', _, _, b'-', _, _] => (&text[..4], &text[5..7], &text[8..]),
        [_, _, b'.', _, _, b'.', _, _] | [_, _, b'.', _, _, b'.', _, _, _, _] => {
            (&text[6..], &text[3..5], &text[..2])
        }
        _ => return None,
    };
    if ![year, month, day]
        .iter()
        .all(|part| part.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return None;
    }
    let year = year.parse::<i16>().ok()? + if year.len() == 2 { 2000 } else { 0 };
    Date::new(year, month.parse().ok()?, day.parse().ok()?).ok()
}

fn yaml_string(node: &YamlNode) -> Option<String> {
    let scalar = ScalarValue::from_scalar(node.as_scalar()?);
    (scalar.scalar_type() == ScalarType::String).then(|| scalar.value().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_returns_only_the_original_yaml() {
        assert_eq!(
            header("\u{feff}---\r\nname: Élan\r\n...\r\nbody"),
            Some("name: Élan\r\n")
        );
        assert_eq!(header("---\n---\nbody"), Some(""));
        assert_eq!(header("body\n---\nname: Later\n---"), None);
        assert_eq!(header("---\nname: Unclosed"), None);
    }

    #[test]
    fn dates_accept_only_supported_scalar_formats() {
        for (entry, expected) in [
            ("date: 2024-02-29 # leap day", Some("2024-02-29")),
            ("date: 31.12.99", Some("2099-12-31")),
            ("date: ' 29.02.2000 '", Some("2000-02-29")),
            ("date: \" 07.03.24 \"", Some("2024-03-07")),
            ("date: 1900-02-29", None),
            ("date: 2024-03-07T00:00:00", None),
            ("date: 7.03.24", None),
            ("date: +024-03-07", None),
            ("date: [2024-03-07]", None),
            ("date: {value: 2024-03-07}", None),
            ("date: |-\n  2024-03-07", None),
            ("date:", None),
            ("", None),
        ] {
            let yaml = format!("name: Atlas\ndescription: A plan\ntags: [work]\n{entry}\n");
            let fields =
                parse_yaml(&yaml).unwrap_or_else(|| panic!("invalid frontmatter: {entry}"));
            assert_eq!(
                fields.date.map(|date| date.to_string()).as_deref(),
                expected,
                "{entry}"
            );
            assert_eq!(fields.name.as_deref(), Some("Atlas"));
            assert_eq!(fields.description.as_deref(), Some("A plan"));
            assert_eq!(fields.tags, ["work"]);
        }
    }

    #[test]
    fn yaml_can_be_parsed_without_a_markdown_document() {
        let fields = parse_yaml("name: Atlas\ntags: [work, true, 7]\n").unwrap();
        assert_eq!(fields.name.as_deref(), Some("Atlas"));
        assert_eq!(fields.tags, ["work"]);
        assert!(parse_yaml("name: First\nname: Second").is_none());
    }
}
