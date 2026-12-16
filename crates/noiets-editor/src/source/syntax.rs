use std::{cell::RefCell, collections::VecDeque, ops::Range, sync::LazyLock};

use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};

use super::Role;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SyntaxRole {
    Comment,
    Keyword,
    Function,
    Variable,
    String,
    Number,
    Type,
    Operator,
    Punctuation,
}

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);

static RUST_STORAGE: LazyLock<Scope> = LazyLock::new(|| Scope::new("storage.type.rust").unwrap());

static SCOPE_ROLES: LazyLock<[(Scope, SyntaxRole); 27]> = LazyLock::new(|| {
    use SyntaxRole::*;
    [
        ("comment", Comment),
        ("punctuation.definition.comment", Comment),
        ("string", String),
        ("punctuation.definition.string", String),
        ("constant.character.escape", String),
        ("constant", Number),
        ("keyword.operator", Operator),
        ("keyword", Keyword),
        ("storage.type.function", Keyword),
        ("storage.type.class", Keyword),
        ("storage.type.variable", Keyword),
        ("storage.type.interface", Keyword),
        ("storage.type.js", Keyword),
        ("storage.type.ts", Keyword),
        ("storage.type.tsx", Keyword),
        ("storage.type", Type),
        ("storage", Keyword),
        ("entity.name.function", Function),
        ("entity.type.function", Function),
        ("support.function", Function),
        ("variable.function", Function),
        ("entity.name.type", Type),
        ("entity.name.class", Type),
        ("support.type", Type),
        ("support.class", Type),
        ("variable", Variable),
        ("punctuation", Punctuation),
    ]
    .map(|(scope, role)| (Scope::new(scope).unwrap(), role))
});

const MAX_LINE_BYTES: usize = 16 * 1024;
const MAX_CACHED_FENCE_BYTES: usize = 64 * 1024;
const MAX_CACHED_FENCES: usize = 64;

thread_local! {
    static CACHE: RefCell<VecDeque<CachedFence>> = const { RefCell::new(VecDeque::new()) };
}

#[derive(PartialEq, Eq)]
struct Piece {
    range: Range<usize>,
    synthetic: Option<Box<str>>,
}

struct CachedFence {
    syntax: &'static SyntaxReference,
    text: Box<str>,
    pieces: Vec<Piece>,
    roles: Box<[Option<Role>]>,
}

pub(super) struct Fence {
    syntax: &'static SyntaxReference,
    range: Range<usize>,
    pieces: Vec<Piece>,
}

impl Fence {
    pub(super) fn new(info: &str, range: Range<usize>) -> Option<Self> {
        let token = info.split_ascii_whitespace().next()?.to_ascii_lowercase();
        let token = match token.as_str() {
            "text" | "plain" | "plain-text" | "plaintext" | "txt" => return None,
            "shell" | "shellscript" | "sh" | "zsh" => "bash",
            "c++" => "cpp",
            "c#" | "csharp" => "cs",
            token => token,
        };
        let syntax = SYNTAXES.find_syntax_by_token(token)?;
        if syntax.name == "Plain Text" {
            return None;
        }
        Some(Self {
            syntax,
            range,
            pieces: Vec::new(),
        })
    }

    pub(super) fn push(&mut self, range: Range<usize>, value: &str) {
        self.pieces.push(Piece {
            synthetic: range.is_empty().then(|| value.into()),
            range: range.start - self.range.start..range.end - self.range.start,
        });
    }

    pub(super) fn highlight(self, text: &str, roles: &mut [Option<Role>]) {
        if self.pieces.is_empty() {
            return;
        }
        let text = &text[self.range.clone()];
        let roles = &mut roles[self.range.clone()];
        let cacheable = text.len() <= MAX_CACHED_FENCE_BYTES;
        if cacheable
            && CACHE.with_borrow_mut(|cache| {
                let index = cache.iter().position(|entry| {
                    std::ptr::eq(entry.syntax, self.syntax)
                        && &*entry.text == text
                        && entry.pieces == self.pieces
                });
                let Some(entry) = index.and_then(|index| cache.remove(index)) else {
                    return false;
                };
                for (target, &role) in roles.iter_mut().zip(&entry.roles) {
                    if role.is_some() {
                        *target = role;
                    }
                }
                cache.push_front(entry);
                true
            })
        {
            return;
        }
        let mut highlighter = Highlighter {
            parser: ParseState::new(self.syntax),
            scopes: ScopeStack::new(),
            input: String::new(),
            start: 0,
            synthetic: 0,
        };
        if self.pieces.iter().all(|piece| {
            let value = piece
                .synthetic
                .as_deref()
                .unwrap_or(&text[piece.range.clone()]);
            highlighter.push(value, piece.range.clone(), roles)
        }) {
            highlighter.finish_line(roles);
        }
        if cacheable {
            let roles = roles
                .iter()
                .map(|role| role.filter(|role| matches!(role, Role::Syntax(_))))
                .collect();
            CACHE.with_borrow_mut(|cache| {
                if cache.len() == MAX_CACHED_FENCES {
                    cache.pop_back();
                }
                cache.push_front(CachedFence {
                    syntax: self.syntax,
                    text: text.into(),
                    pieces: self.pieces,
                    roles,
                });
            });
        }
    }
}

struct Highlighter {
    parser: ParseState,
    scopes: ScopeStack,
    input: String,
    start: usize,
    synthetic: usize,
}

impl Highlighter {
    fn push(&mut self, piece: &str, range: Range<usize>, roles: &mut [Option<Role>]) -> bool {
        if range.is_empty() {
            if self.input.is_empty() {
                self.start = range.start;
            }
            self.synthetic += piece.len();
            self.input.push_str(piece);
            return true;
        }
        let mut end = range.start;
        for part in piece.split_inclusive('\n') {
            if self.input.len() + part.trim_end_matches('\n').len() > MAX_LINE_BYTES {
                return false;
            }
            if self.input.is_empty() {
                self.start = end;
            }
            end += part.len();
            self.input.push_str(part);
            if part.ends_with('\n') {
                self.finish_line(roles);
            }
        }
        true
    }

    fn finish_line(&mut self, roles: &mut [Option<Role>]) {
        if self.input.is_empty() {
            return;
        }
        if !self.input.ends_with('\n') {
            self.input.push('\n');
        }
        if let Ok(ops) = self.parser.parse_line(&self.input, &SYNTAXES) {
            let mut from = 0;
            for (to, op) in ops {
                self.paint(from..to, roles);
                from = to;
                if self.scopes.apply(&op).is_err() {
                    break;
                }
            }
            self.paint(from..self.input.len() - 1, roles);
        }
        self.input.clear();
        self.synthetic = 0;
    }

    fn paint(&self, range: Range<usize>, roles: &mut [Option<Role>]) {
        let from = range.start.max(self.synthetic);
        let to = range.end.min(self.input.len() - 1);
        if from >= to || !self.input.is_char_boundary(from) || !self.input.is_char_boundary(to) {
            return;
        }
        let rust_keyword = matches!(&self.input[from..to], "let" | "const" | "static");
        let role = self
            .scopes
            .scopes
            .iter()
            .rev()
            .find_map(|scope| {
                if rust_keyword && *scope == *RUST_STORAGE {
                    return Some(SyntaxRole::Keyword);
                }
                SCOPE_ROLES
                    .iter()
                    .find_map(|(prefix, role)| prefix.is_prefix_of(*scope).then_some(*role))
            })
            .unwrap_or(SyntaxRole::Variable);
        let from = self.start + from - self.synthetic;
        let to = self.start + to - self.synthetic;
        roles[from..to].fill(Some(Role::Syntax(role)));
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{SourceLine, highlighted_lines},
        *,
    };

    fn assert_role(source: &str, view: &[SourceLine], token: &str, expected: SyntaxRole) {
        let from = source.find(token).unwrap();
        let to = from + token.len();
        for (byte, _) in source[from..to].char_indices() {
            let byte = from + byte;
            let actual = view.iter().find_map(|line| {
                if !line.range.contains(&byte) {
                    return None;
                }
                let relative = byte - line.range.start;
                line.spans
                    .iter()
                    .find(|span| span.range.contains(&relative))
                    .map(|span| span.role)
            });
            assert_eq!(
                actual,
                Some(Role::Syntax(expected)),
                "{token:?} in {source:?}"
            );
        }
    }

    #[test]
    fn recognizes_common_fence_languages_and_all_roles() {
        use SyntaxRole::*;
        let rust =
            "```Rust example\nfn grow(seed: i32) { let total = seed + 42; // growth\n\"雪\" }\n```";
        let view = highlighted_lines(rust);
        for (token, role) in [
            ("fn", Keyword),
            ("let", Keyword),
            ("grow", Function),
            ("total", Variable),
            ("i32", Type),
            ("+", Operator),
            ("42", Number),
            (";", Punctuation),
            ("// growth", Comment),
            ("雪", String),
        ] {
            assert_role(rust, &view, token, role);
        }
        for (language, snippet, token, role) in [
            ("py", "return '雪'", "return", Keyword),
            ("js", "const width = 42", "const", Keyword),
            ("javascript", "function grow() {}", "grow", Function),
            ("ts", "interface Box { width: number }", "Box", Type),
            ("tsx", "const node = <Box width={42} />", "42", Number),
            ("json", "{\"name\": \"雪\"}", "雪", String),
            ("swift", "func grow() {}", "grow", Function),
            ("shell", "echo \"雪\"", "雪", String),
            ("cpp", "return 42;", "42", Number),
            ("toml", "width = 42", "42", Number),
        ] {
            let source = format!("~~~{language}\n{snippet}\n~~~");
            assert_role(&source, &highlighted_lines(&source), token, role);
        }
    }

    #[test]
    fn keeps_multiline_state_with_nested_prefixes_and_resets_it_at_fences() {
        use SyntaxRole::*;
        let source = concat!(
            "> - ```rust\r\n",
            ">   /* open\r\n",
            ">   even 🌳\r\n",
            ">   close */\r\n",
            ">   let height = 37;\r\n",
            ">   /* never closes\r\n",
            ">   ```\r\n",
            "\r\n",
            "```python\r\n",
            "value = \"\"\"start\r\n",
            "雪 falls\r\n",
            "end\"\"\"\r\n",
            "print(99)"
        );
        let lf = source.replace("\r\n", "\n");
        for source in [source, &lf] {
            let view = highlighted_lines(source);
            for (token, role) in [
                ("even 🌳", Comment),
                ("37", Number),
                ("雪 falls", String),
                ("99", Number),
            ] {
                assert_role(source, &view, token, role);
            }
            for line in &view {
                let text = &source[line.range.clone()];
                let mut end = 0;
                for span in &line.spans {
                    assert_eq!(span.range.start, end);
                    end = span.range.end;
                    assert!(text.is_char_boundary(end));
                }
                assert_eq!(end, text.len());
            }
        }
        let view = highlighted_lines(source);
        for (index, content) in [(0, "> - ```rust"), (2, ">   even 🌳"), (6, ">   ```")] {
            let line = &view[index];
            assert_eq!(&source[line.range.clone()], content);
            assert_eq!(line.spans[0].role, Role::Marker);
            assert!(line.spans[0].range.end >= 4);
        }
        assert!(
            view[6]
                .spans
                .iter()
                .all(|span| !matches!(span.role, Role::Syntax(_)))
        );
        let tab = "  ```py\n\twidth = 42\n  ```";
        assert_role(tab, &highlighted_lines(tab), "42", Number);
    }

    #[test]
    fn reuses_cached_fences_after_prose_moves_their_offsets() {
        let source = "```rust\nlet width = 42;\n```";
        assert_role(source, &highlighted_lines(source), "42", SyntaxRole::Number);
        let cached = || CACHE.with_borrow(|cache| cache.front().unwrap().roles.as_ptr());
        let original = cached();
        let edited = format!("A new 🌳 paragraph.\n\n{source}");
        assert_role(
            &edited,
            &highlighted_lines(&edited),
            "42",
            SyntaxRole::Number,
        );
        assert_eq!(cached(), original);
    }

    #[test]
    fn falls_back_to_plain_code_after_a_very_long_line() {
        let source = format!("```python\n{} = 42\nprint(99)\n```", "a".repeat(20_000));
        let view = highlighted_lines(&source);
        assert!(
            view[1..=2]
                .iter()
                .all(|line| { line.spans.iter().all(|span| span.role == Role::Code) })
        );
    }

    #[test]
    fn leaves_untyped_code_and_nonfences_on_markdown_styles() {
        let source = concat!(
            "Use `let x = 1` inline.\n\n",
            "    ```rust\n    let x = 1;\n    ```\n\n",
            "```text\nlet x = 1;\n```\n\n",
            "```language-not-bundled\nlet x = 1;\n```\n\n",
            "```\nlet x = 1;\n```\n"
        );
        let view = highlighted_lines(source);
        assert!(
            view.iter()
                .flat_map(|line| &line.spans)
                .all(|span| !matches!(span.role, Role::Syntax(_)))
        );
        assert_eq!(view[0].spans[2].role, Role::Code);
    }
}
