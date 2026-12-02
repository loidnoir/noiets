use std::{fs, path::Path};

#[test]
fn colour_literals_live_in_the_theme() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    scan(&root.join("src"), &root.join("src/theme.rs"));
    scan(&root.join("../noiets/src"), &root.join("src/theme.rs"));
}

fn scan(dir: &Path, theme: &Path) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            scan(&path, theme);
        } else if path.extension().is_some_and(|ext| ext == "rs")
            && path != theme
            && !path
                .file_stem()
                .unwrap()
                .to_string_lossy()
                .ends_with("tests")
        {
            let source = fs::read_to_string(&path).unwrap();
            let production = source.split("#[cfg(test)]\nmod tests {").next().unwrap();
            let tokens = production
                .split_inclusive(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
                .flat_map(|part| {
                    let word =
                        part.trim_end_matches(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_');
                    [word, part[word.len()..].trim()]
                })
                .filter(|token| !token.is_empty())
                .collect::<Vec<_>>();
            for (i, token) in tokens.iter().enumerate() {
                let hex_colour = token
                    .strip_prefix("0x")
                    .is_some_and(|hex| hex.chars().filter(char::is_ascii_hexdigit).count() >= 6);
                let colour_call = matches!(*token, "rgb" | "rgba" | "hsla" | "srgb" | "gray")
                    && tokens.get(i + 1) == Some(&"(");
                let literal_hue = *token == "h"
                    && tokens.get(i + 1) == Some(&":")
                    && tokens
                        .get(i + 2)
                        .is_some_and(|value| value.starts_with(|ch: char| ch.is_ascii_digit()));
                assert!(
                    !(hex_colour || colour_call || literal_hue),
                    "colour literal in {}: {token}",
                    path.display()
                );
            }
        }
    }
}
