use std::{
    collections::HashMap,
    env, fs,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use editor::ImageSource;

pub struct ImagePaths {
    note: Option<PathBuf>,
    vault: Option<PathBuf>,
    names: OnceLock<HashMap<String, PathBuf>>,
}

impl ImagePaths {
    pub fn new(note: Option<PathBuf>, vault: Option<PathBuf>) -> Self {
        Self {
            note,
            vault,
            names: OnceLock::new(),
        }
    }

    pub fn resolve(&self, reference: &str) -> Option<ImageSource> {
        if reference.trim().starts_with("https://") || reference.trim().starts_with("http://") {
            return Some(ImageSource::Remote(reference.trim().to_owned()));
        }
        let decoded = percent_decode(reference).unwrap_or_else(|| reference.to_owned());
        let path = decoded.trim();
        if path.is_empty() {
            return None;
        }
        let expanded = path
            .strip_prefix("~/")
            .and_then(|rest| env::var_os("HOME").map(|home| PathBuf::from(home).join(rest)))
            .unwrap_or_else(|| PathBuf::from(path));
        let local = if expanded.is_absolute() {
            expanded.is_file().then_some(expanded)
        } else {
            self.note
                .iter()
                .chain(self.vault.iter())
                .map(|root| root.join(path))
                .find(|file| file.is_file())
                .or_else(|| {
                    self.vault
                        .as_ref()
                        .filter(|_| !path.contains('/'))
                        .map(|root| root.join("assets").join(path))
                        .filter(|file| file.is_file())
                })
        };
        local
            .or_else(|| {
                let name = expanded_basename(path)?;
                self.names
                    .get_or_init(|| self.vault.as_deref().map_or_else(HashMap::new, vault_names))
                    .get(&name)
                    .cloned()
            })
            .map(ImageSource::Local)
    }
}

fn expanded_basename(path: &str) -> Option<String> {
    Path::new(path).file_name()?.to_str().map(str::to_lowercase)
}

fn vault_names(root: &Path) -> HashMap<String, PathBuf> {
    let mut names = HashMap::new();
    let mut pending = vec![root.to_owned()];
    while let Some(dir) = pending.pop() {
        let Ok(children) = fs::read_dir(dir) else {
            continue;
        };
        let mut children: Vec<_> = children.flatten().collect();
        children.sort_by_key(fs::DirEntry::file_name);
        for child in children {
            let name = child.file_name().to_string_lossy().to_lowercase();
            if name.starts_with('.') {
                continue;
            }
            let Ok(kind) = child.file_type() else {
                continue;
            };
            let path = child.path();
            if kind.is_dir() {
                pending.push(path);
            } else if path.is_file()
                && path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| {
                        matches!(
                            ext.to_ascii_lowercase().as_str(),
                            "png"
                                | "jpg"
                                | "jpeg"
                                | "gif"
                                | "heic"
                                | "webp"
                                | "tiff"
                                | "tif"
                                | "bmp"
                                | "svg"
                                | "pdf"
                        )
                    })
            {
                names.entry(name).or_insert(path);
            }
        }
    }
    names
}

fn percent_decode(input: &str) -> Option<String> {
    let mut bytes = input.bytes();
    let mut decoded = Vec::new();
    while let Some(byte) = bytes.next() {
        let decoded_byte = if byte == b'%' {
            let hi = char::from(bytes.next()?).to_digit(16)?;
            let lo = char::from(bytes.next()?).to_digit(16)?;
            (hi * 16 + lo) as u8
        } else {
            byte
        };
        decoded.push(decoded_byte);
    }
    String::from_utf8(decoded).ok()
}

pub fn file_url(path: &Path) -> Option<String> {
    let path = fs::canonicalize(path).ok()?;
    let mut url = String::from("file://");
    use std::fmt::Write as _;
    for byte in path.as_os_str().as_encoded_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'.' | b'_' | b'~') {
            url.push(char::from(*byte));
        } else {
            write!(url, "%{byte:02X}").unwrap();
        }
    }
    Some(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolver_obeys_note_vault_assets_and_filename_order() {
        let base = env::temp_dir().join(format!("noiets-paths-{}", std::process::id()));
        let note = base.join("note");
        let vault = base.join("vault");
        for dir in [&note, &vault.join("assets"), &vault.join("other")] {
            fs::create_dir_all(dir).unwrap();
        }
        let paths = ImagePaths::new(Some(note.clone()), Some(vault.clone()));
        let files = [
            note.join("a b.png"),
            vault.join("a b.png"),
            vault.join("assets/a b.png"),
            vault.join("other/A B.PNG"),
        ];
        for file in &files {
            fs::write(file, []).unwrap();
        }
        assert_eq!(
            paths.resolve(files[0].to_str().unwrap()),
            Some(ImageSource::Local(files[0].clone()))
        );
        assert!(file_url(&files[0]).unwrap().ends_with("/note/a%20b.png"));
        for (i, file) in files.iter().enumerate() {
            assert_eq!(
                paths.resolve("a%20b.png"),
                Some(ImageSource::Local(file.clone()))
            );
            if i < 3 {
                fs::remove_file(file).unwrap();
            }
        }
        assert_eq!(
            paths.resolve("https://a.test/a%20b.png"),
            Some(ImageSource::Remote("https://a.test/a%20b.png".into()))
        );
        assert_eq!(paths.resolve("no-such.png"), None);
        fs::remove_dir_all(base).unwrap();
    }
}
