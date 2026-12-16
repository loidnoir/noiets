use std::{
    fs, io,
    path::{Path, PathBuf},
};

use jiff::{Timestamp, civil::Date};

use crate::frontmatter;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub path: PathBuf,
    pub name: String,
    pub tags: Vec<String>,
    pub description: Option<String>,
    pub date: Option<Date>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

pub(crate) fn extract(path: &Path, text: &str, attrs: &fs::Metadata) -> io::Result<Note> {
    let modified = attrs.modified()?;
    let created = attrs.created().unwrap_or(modified);
    Ok(from_text(
        path,
        text,
        Timestamp::try_from(created).map_err(io::Error::other)?,
        Timestamp::try_from(modified).map_err(io::Error::other)?,
    ))
}

pub(crate) fn from_text(
    path: &Path,
    text: &str,
    created_at: Timestamp,
    updated_at: Timestamp,
) -> Note {
    let header = frontmatter::header(text)
        .and_then(frontmatter::parse_yaml)
        .unwrap_or_default();
    Note {
        path: path.to_owned(),
        name: header.name.unwrap_or_else(|| {
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        }),
        tags: header.tags,
        description: header.description,
        date: header.date,
        created_at,
        updated_at,
    }
}

pub(crate) const NEW_NOTE_TEMPLATE: &str = "---\ntags: []\n---\n";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_header_only_and_uses_filesystem_dates() -> io::Result<()> {
        let attrs = tempfile::tempfile()?.metadata()?;
        let path = Path::new("Work/Note.md");
        let text = "\u{feff}---\r\nname: 'The note'\ntags:\n  - work\n  - 'two words'\n  - {not: a tag}\ndescription: >-\n  A short\n  description.\ncreated_at: 2020-05-06\nupdated_at: 2000-01-01\n...\r\n#body-tag";
        let note = extract(path, text, &attrs)?;
        assert_eq!(note.path, path);
        assert_eq!(note.name, "The note");
        assert_eq!(note.tags, ["work", "two words"]);
        assert_eq!(note.description.as_deref(), Some("A short description."));
        assert_eq!(
            note.created_at,
            Timestamp::try_from(attrs.created().or_else(|_| attrs.modified())?).unwrap()
        );
        assert_eq!(
            note.updated_at,
            Timestamp::try_from(attrs.modified()?).unwrap()
        );

        let text = "---\nname: '  '\ncreated_at: 2020-05-06T12:00:00\n---\n#body-tag";
        let note = extract(path, text, &attrs)?;
        assert_eq!(note.name, "Note");
        assert!(note.tags.is_empty());
        assert_eq!(note.description, None);
        assert_eq!(
            note.created_at,
            Timestamp::try_from(attrs.created().or_else(|_| attrs.modified())?).unwrap()
        );
        Ok(())
    }
}
