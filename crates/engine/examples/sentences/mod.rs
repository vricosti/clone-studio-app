//! Measurement sentences of the examples, per language: one per line in
//! `examples/sentences/<lang>/<name>.txt` (blank lines and `#` comments
//! skipped), read at run time so that no human-language text sits in code.

use std::path::PathBuf;

/// The sentences `name` in `lang` (`--lang`, else French, the language
/// the trials were run in).
pub fn lines(name: &str) -> Vec<String> {
    let lang = std::env::args()
        .skip_while(|a| a != "--lang")
        .nth(1)
        .unwrap_or_else(|| "fr".into());
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("examples/sentences")
        .join(&lang)
        .join(format!("{name}.txt"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(String::from)
        .collect()
}

/// The one sentence of `name` in `lang`.
#[allow(dead_code)]
pub fn one(name: &str) -> String {
    lines(name).into_iter().next().unwrap_or_default()
}
