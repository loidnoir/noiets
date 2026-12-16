#[cfg(unix)]
use std::os::unix::ffi::{OsStrExt, OsStringExt};
#[cfg(windows)]
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::{ffi::OsString, io, path::Path};

use jiff::Timestamp;
use rusqlite::{Connection, OpenFlags, Row, Transaction, TransactionBehavior, params, types::Type};

use crate::Note;

#[derive(Debug)]
pub(crate) struct Index {
    db: Connection,
}

impl Index {
    pub(crate) fn open(path: Option<&Path>) -> io::Result<Self> {
        let mut db = match path {
            Some(path) => Connection::open_with_flags(
                path,
                (OpenFlags::default() - OpenFlags::SQLITE_OPEN_URI)
                    | OpenFlags::SQLITE_OPEN_NOFOLLOW,
            ),
            None => Connection::open_in_memory(),
        }
        .map_err(io::Error::other)?;
        db.pragma_update(None, "foreign_keys", true)
            .map_err(io::Error::other)?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(io::Error::other)?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS notes (
                path BLOB PRIMARY KEY NOT NULL,
                name TEXT NOT NULL,
                description TEXT,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                date TEXT
            );
            CREATE TABLE IF NOT EXISTS note_tags (
                path BLOB NOT NULL REFERENCES notes(path) ON DELETE CASCADE,
                position INTEGER NOT NULL,
                tag TEXT NOT NULL,
                PRIMARY KEY (path, position)
            );
            CREATE INDEX IF NOT EXISTS note_tags_by_tag ON note_tags(tag, path);",
        )
        .map_err(io::Error::other)?;
        let has_date: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('notes') WHERE name = 'date')",
                [],
                |row| row.get(0),
            )
            .map_err(io::Error::other)?;
        if !has_date {
            tx.execute("ALTER TABLE notes ADD COLUMN date TEXT", [])
                .map_err(io::Error::other)?;
        }
        tx.commit().map_err(io::Error::other)?;
        Ok(Self { db })
    }

    pub(crate) fn replace_all<'a, T>(
        &mut self,
        notes: impl IntoIterator<Item = &'a Note>,
        verify: impl FnOnce() -> io::Result<T>,
    ) -> io::Result<T> {
        let tx = self.db.transaction().map_err(io::Error::other)?;
        tx.execute("DELETE FROM notes", [])
            .map_err(io::Error::other)?;
        for note in notes {
            write_note(&tx, note).map_err(io::Error::other)?;
        }
        let verified = verify()?;
        tx.commit().map_err(io::Error::other)?;
        Ok(verified)
    }

    pub(crate) fn upsert(&mut self, note: &Note) -> io::Result<()> {
        let tx = self.db.transaction().map_err(io::Error::other)?;
        write_note(&tx, note).map_err(io::Error::other)?;
        tx.commit().map_err(io::Error::other)
    }

    pub(crate) fn notes(&self, tag: Option<&str>) -> rusqlite::Result<Vec<Note>> {
        let mut query = self.db.prepare_cached(
            "SELECT n.rowid, n.path, n.name, n.description, n.created_at, n.updated_at, n.date, t.tag
             FROM notes n
             LEFT JOIN note_tags t ON t.path = n.path
             WHERE ?1 IS NULL OR EXISTS (
                 SELECT 1 FROM note_tags WHERE tag = ?1 AND path = n.path
             )
             ORDER BY n.path, t.position",
        )?;
        let mut rows = query.query([tag])?;
        let mut notes: Vec<Note> = Vec::new();
        let mut previous_id = None;
        while let Some(row) = rows.next()? {
            let id = row.get::<_, i64>(0)?;
            let tag = row.get::<_, Option<String>>(7)?;
            if let Some(note) = notes.last_mut().filter(|_| previous_id == Some(id)) {
                note.tags.extend(tag);
            } else {
                let bytes: Vec<u8> = row.get(1)?;
                #[cfg(unix)]
                let path = OsString::from_vec(bytes).into();
                #[cfg(windows)]
                let path = {
                    let chunks = bytes.chunks_exact(2);
                    if !chunks.remainder().is_empty() {
                        return Err(rusqlite::Error::FromSqlConversionFailure(
                            1,
                            Type::Blob,
                            Box::new(io::Error::new(
                                io::ErrorKind::InvalidData,
                                "invalid path encoding",
                            )),
                        ));
                    }
                    let units: Vec<u16> =
                        chunks.map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                    OsString::from_wide(&units).into()
                };
                notes.push(Note {
                    path,
                    name: row.get(2)?,
                    description: row.get(3)?,
                    created_at: read_timestamp(row, 4)?,
                    updated_at: read_timestamp(row, 5)?,
                    date: row
                        .get::<_, Option<String>>(6)?
                        .and_then(|date| date.parse().ok()),
                    tags: tag.into_iter().collect(),
                });
                previous_id = Some(id);
            }
        }
        notes.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(notes)
    }
}

fn write_note(tx: &Transaction<'_>, note: &Note) -> rusqlite::Result<()> {
    let path = note.path.as_os_str();
    #[cfg(unix)]
    let path = path.as_bytes();
    #[cfg(windows)]
    let path: Vec<u8> = path.encode_wide().flat_map(u16::to_le_bytes).collect();
    tx.prepare_cached(
        "INSERT OR REPLACE INTO notes (path, name, description, created_at, updated_at, date)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?
    .execute(params![
        path,
        note.name,
        note.description,
        note.created_at.to_string(),
        note.updated_at.to_string(),
        note.date.map(|date| date.to_string()),
    ])?;
    let mut insert =
        tx.prepare_cached("INSERT INTO note_tags (path, position, tag) VALUES (?1, ?2, ?3)")?;
    for (position, tag) in (0i64..).zip(&note.tags) {
        insert.execute(params![path, position, tag])?;
    }
    Ok(())
}

fn read_timestamp(row: &Row<'_>, column: usize) -> rusqlite::Result<Timestamp> {
    row.get::<_, String>(column)?
        .parse()
        .map_err(|err| rusqlite::Error::FromSqlConversionFailure(column, Type::Text, Box::new(err)))
}
