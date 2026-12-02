use std::{
    collections::HashMap,
    fs,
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
        let expanded = expand_tilde(path).unwrap_or_else(|| PathBuf::from(path));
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
                let vault = self.vault.as_deref()?;
                if let Some(index) = self.names.get() {
                    index
                        .get(&name)
                        .filter(|file| file.is_file())
                        .cloned()
                        .or_else(|| vault_names(vault).remove(&name))
                } else {
                    self.names
                        .get_or_init(|| vault_names(vault))
                        .get(&name)
                        .cloned()
                }
            })
            .and_then(|file| fs::canonicalize(file).ok())
            .map(ImageSource::Local)
    }
}

fn expand_tilde(path: &str) -> Option<PathBuf> {
    let path = path.strip_prefix('~')?;
    let (user, tail) = path.split_once('/').unwrap_or((path, ""));
    let home = if user.is_empty() {
        std::env::home_dir()
    } else {
        user_home(user)
    }?;
    Some(home.join(tail.trim_start_matches('/')))
}

#[cfg(target_os = "macos")]
fn user_home(user: &str) -> Option<PathBuf> {
    let lookup = std::process::Command::new("/usr/bin/dscacheutil")
        .args(["-q", "user", "-a", "name", user])
        .output()
        .ok()?;
    if !lookup.status.success() {
        return None;
    }
    let record = std::str::from_utf8(&lookup.stdout).ok()?;
    record
        .lines()
        .find_map(|line| line.strip_prefix("dir: "))
        .map(PathBuf::from)
}

#[cfg(not(target_os = "macos"))]
fn user_home(_: &str) -> Option<PathBuf> {
    None
}

fn expanded_basename(path: &str) -> Option<String> {
    Path::new(path).file_name()?.to_str().map(str::to_lowercase)
}

fn vault_names(root: &Path) -> HashMap<String, PathBuf> {
    let mut names = HashMap::new();
    index_directory(root, &mut names);
    names
}

fn index_directory(dir: &Path, names: &mut HashMap<String, PathBuf>) {
    let Ok(children) = fs::read_dir(dir) else {
        return;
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
            index_directory(&path, names);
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
            names.insert(name, path);
        }
    }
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
    if !path.is_absolute() {
        return None;
    }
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
    use std::env;

    #[cfg(target_os = "macos")]
    #[test]
    fn expands_named_home_directory() {
        let user = std::process::Command::new("/usr/bin/id")
            .arg("-un")
            .output()
            .unwrap();
        let user = std::str::from_utf8(&user.stdout).unwrap().trim();
        let path = ImagePaths::new(None, None);
        let filename = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let home = PathBuf::from(env::var_os("HOME").unwrap());
        let relative = filename.strip_prefix(home).unwrap();
        assert_eq!(
            path.resolve(&format!("~{user}/{}", relative.display())),
            Some(ImageSource::Local(filename.canonicalize().unwrap()))
        );
    }

    #[test]
    fn resolver_obeys_note_vault_assets_and_filename_order() {
        let base = env::temp_dir().join(format!("noiets-paths-{}", std::process::id()));
        let note = base.join("note");
        let vault = base.join("vault");
        for dir in [
            &note,
            &vault.join("assets"),
            &vault.join("other"),
            &vault.join("zzz"),
        ] {
            fs::create_dir_all(dir).unwrap();
        }
        let paths = ImagePaths::new(Some(note.clone()), Some(vault.clone()));
        fs::write(vault.join("other/dup.svg"), []).unwrap();
        fs::write(vault.join("zzz/dup.svg"), []).unwrap();
        assert_eq!(
            paths.resolve("dup.svg"),
            Some(ImageSource::Local(
                vault.join("zzz/dup.svg").canonicalize().unwrap()
            ))
        );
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
            Some(ImageSource::Local(files[0].canonicalize().unwrap()))
        );
        assert!(file_url(&files[0]).unwrap().ends_with("/note/a%20b.png"));
        assert_eq!(
            file_url(Path::new("/noiets/not-on-disk.png")),
            Some("file:///noiets/not-on-disk.png".into())
        );
        assert_eq!(file_url(Path::new("relative.png")), None);
        for (i, file) in files.iter().enumerate() {
            assert_eq!(
                paths.resolve("a%20b.png"),
                Some(ImageSource::Local(file.canonicalize().unwrap()))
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
