use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Panics when two `applog!` calls in the `.rs` files under `dir` have the same tag and id.
/// Leading zeros do not count: `PAY, 5` and `PAY, 005` are the same.
///
/// Skips hidden directories, links, and build directories: those with a `CACHEDIR.TAG`, and
/// `target` next to a `Cargo.toml`.
/// Does not see a tag or id passed through another macro.
///
/// ```no_run
/// // In a #[test] of your project:
/// applog::assert_unique_ids("src");
/// ```
#[track_caller]
pub fn assert_unique_ids(dir: impl AsRef<Path>) {
    let mut files = Vec::new();
    collect_files(dir.as_ref(), &mut files);

    let mut places: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for file in files {
        let source = fs::read_to_string(&file)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", file.display()));
        for (line, id) in find_ids(&source) {
            let place = format!("{}:{line}", file.display());
            places.entry(id).or_default().push(place);
        }
    }

    let mut report = String::new();
    for (id, places) in places.iter().filter(|(_, places)| places.len() > 1) {
        report += &format!("\n  {id}\n    {}", places.join("\n    "));
    }
    assert!(report.is_empty(), "duplicate log ids:{report}");
}

#[track_caller]
fn collect_files(dir: &Path, files: &mut Vec<PathBuf>) {
    let mut entries: Vec<fs::DirEntry> = fs::read_dir(dir)
        .and_then(|entries| entries.collect())
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", dir.display()));
    entries.sort_by_key(|entry| entry.path());
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        // Does not follow links, which can lead back to a parent directory.
        let kind = entry
            .file_type()
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        if kind.is_dir() {
            // Cargo does not write the tag into a `target` that existed before the build.
            let is_build = path.join("CACHEDIR.TAG").exists()
                || name == "target" && dir.join("Cargo.toml").exists();
            if !name.starts_with('.') && !is_build {
                collect_files(&path, files);
            }
        } else if kind.is_file() && name.ends_with(".rs") {
            files.push(path);
        }
    }
}

/// The line number of every `applog!` call, with its tag and id as `PAY, 5`.
fn find_ids(source: &str) -> Vec<(usize, String)> {
    let tokens = tokens(source);
    let call = |window: &[(usize, Token)]| match window {
        [
            (line, Token::Ident(name)),
            (_, Token::Punct('!')),
            (_, Token::Punct('(' | '[' | '{')),
            (_, Token::Ident(_)),
            (_, Token::Punct(',')),
            (_, Token::Ident(tag)),
            (_, Token::Punct(',')),
            (_, Token::Num(id)),
        ] if name == "applog" => Some((*line, format!("{tag}, {}", id.trim_start_matches('0')))),
        _ => None,
    };
    tokens.windows(8).filter_map(call).collect()
}

enum Token {
    Ident(String),
    Num(String),
    /// A string literal. Its content does not matter, only that it is not code.
    Str,
    Punct(char),
}

/// Splits Rust source just well enough to tell code from comments and strings.
fn tokens(source: &str) -> Vec<(usize, Token)> {
    let chars: Vec<char> = source.chars().collect();
    let at = |i: usize| chars.get(i).copied().unwrap_or('\0');
    let text = |from: usize, to: usize| chars[from..to.min(chars.len())].iter().collect();
    let mut tokens = Vec::new();
    let mut line = 1;
    let mut i = 0;
    while i < chars.len() {
        let start = i;
        let mut token = None;
        match chars[i] {
            '/' if at(i + 1) == '/' => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            '/' if at(i + 1) == '*' => {
                let mut depth = 0;
                while i < chars.len() {
                    match (chars[i], at(i + 1)) {
                        ('/', '*') => (depth, i) = (depth + 1, i + 2),
                        ('*', '/') => (depth, i) = (depth - 1, i + 2),
                        _ => i += 1,
                    }
                    if depth == 0 {
                        break;
                    }
                }
            }
            '"' => {
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    i += if chars[i] == '\\' { 2 } else { 1 };
                }
                token = Some(Token::Str);
                i += 1;
            }
            // A character such as '"' or '\'', otherwise the start of a lifetime.
            '\'' if at(i + 1) == '\\' => {
                i += 3;
                while i < chars.len() && chars[i] != '\'' {
                    i += 1;
                }
                i += 1;
            }
            '\'' => i += if at(i + 2) == '\'' { 3 } else { 1 },
            c if c.is_alphabetic() || c == '_' => {
                while at(i).is_alphanumeric() || at(i) == '_' {
                    i += 1;
                }
                let word: String = text(start, i);
                let hashes = chars[i..].iter().take_while(|c| **c == '#').count();
                if matches!(&*word, "r" | "br" | "cr") && at(i + hashes) == '"' {
                    let open = i + hashes + 1;
                    let is_end =
                        |end: usize| chars[end] == '"' && (1..=hashes).all(|n| at(end + n) == '#');
                    let end = (open..chars.len())
                        .find(|end| is_end(*end))
                        .unwrap_or(chars.len());
                    token = Some(Token::Str);
                    i = end + 1 + hashes;
                } else {
                    token = Some(Token::Ident(word));
                }
            }
            c if c.is_ascii_digit() => {
                while at(i).is_alphanumeric() || at(i) == '_' {
                    i += 1;
                }
                token = Some(Token::Num(text(start, i)));
            }
            c => {
                i += 1;
                if !c.is_whitespace() {
                    token = Some(Token::Punct(c));
                }
            }
        }
        if let Some(token) = token {
            tokens.push((line, token));
        }
        i = i.min(chars.len());
        line += chars[start..i].iter().filter(|c| **c == '\n').count();
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_calls_but_not_comments_or_strings() {
        let src = r##"
applog!(info, A, 1, "x");
// applog!(info, NO, 1, "x");
/* a /* applog!(info, NO, 2, "x"); */ b */
let s = "applog!(info, NO, 3, 1)"; let r = r#"applog!(info, NO, 4, "x")"#;
let q = '"'; fn f<'a>(x: &'a str) { applog::applog!(
    error,
    A, 2, "x"); }
applog! { warn, A, 3, "x" }
let e = '\''; let u = '\u{22}'; let m = "two
lines"; applog!(info, A_2, 0004, "x");
"##;
        let expected = [(2, "A, 1"), (6, "A, 2"), (9, "A, 3"), (11, "A_2, 4")];
        assert_eq!(find_ids(src), expected.map(|(n, id)| (n, id.to_string())));
    }

    fn write(dir: &Path, name: &str, text: &str) {
        let path = dir.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    const CALL: &str = r#"applog!(info, A, 1, "x");"#;

    #[test]
    fn unique_ids_pass() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "a.rs",
            "Cargo.toml",
            "target/c.rs",
            "build/CACHEDIR.TAG",
            "build/c.rs",
            ".git/d.rs",
            "e.txt",
        ] {
            write(dir.path(), name, CALL);
        }
        write(dir.path(), "sub/b.rs", r#"applog!(info, A, 2, "x");"#);
        assert_unique_ids(dir.path());
    }

    #[test]
    fn duplicates_are_reported_with_location() {
        let dir = tempfile::tempdir().unwrap();
        let second = r#"applog!(info, A, 2, "x");"#;
        write(dir.path(), "a.rs", &format!("{CALL}\n{second}"));
        write(dir.path(), "sub/b.rs", &format!("\n\n{CALL}"));
        let panic = std::panic::catch_unwind(|| assert_unique_ids(dir.path())).unwrap_err();
        let msg = panic.downcast_ref::<String>().unwrap();
        for part in ["A, 1", "a.rs:1", "b.rs:3"] {
            assert!(msg.contains(part), "{msg}");
        }
        assert!(!msg.contains("A, 2"), "{msg}");
    }

    #[test]
    #[should_panic(expected = "duplicate log ids")]
    fn a_module_named_target_is_checked() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "a.rs", CALL);
        write(dir.path(), "target/mod.rs", CALL);
        assert_unique_ids(dir.path());
    }

    #[test]
    fn leading_zeros_count_as_the_same_id() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "a.rs", r#"applog!(info, PAY, 5, "x");"#);
        write(dir.path(), "b.rs", r#"applog!(info, PAY, 005, "x");"#);
        let panic = std::panic::catch_unwind(|| assert_unique_ids(dir.path())).unwrap_err();
        let msg = panic.downcast_ref::<String>().unwrap();
        for part in ["PAY, 5", "a.rs:1", "b.rs:1"] {
            assert!(msg.contains(part), "{msg}");
        }
    }

    #[test]
    fn the_same_number_under_other_tags_is_fine() {
        let dir = tempfile::tempdir().unwrap();
        let calls = r#"applog!(info, PAY, 5, "x"); applog!(info, APP, 5, "x");"#;
        write(dir.path(), "a.rs", calls);
        assert_unique_ids(dir.path());
    }

    #[test]
    #[should_panic(expected = "no-such-dir")]
    fn missing_directory_fails() {
        assert_unique_ids("no-such-dir");
    }

    #[test]
    fn links_are_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "a.rs", CALL);
        let link = dir.path().join("link");
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.path(), &link).unwrap();
        // A junction, because a symbolic link needs special rights on Windows.
        #[cfg(windows)]
        assert!(
            std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .args([&link, dir.path()])
                .output()
                .unwrap()
                .status
                .success()
        );
        assert!(link.join("a.rs").exists());
        assert_unique_ids(dir.path());
    }
}
