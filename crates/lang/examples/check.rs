//! Checks a folder of language files without rebuilding the app:
//! `cargo run -p cs-lang --example check -- crates/lang/files [code…]`
//! prints the errors (and, for the codes given, the warnings; with
//! `LIST_MISSING=1`, every key they lack).

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().unwrap_or_else(|| "crates/lang/files".into());
    let codes: Vec<String> = args.collect();
    let r = cs_lang::check_dir(std::path::Path::new(&dir));
    for w in &r.warnings {
        if codes.iter().any(|c| w.starts_with(&format!("{c} "))) {
            println!("warning: {w}");
        }
    }
    if std::env::var_os("LIST_MISSING").is_some() {
        for (c, k) in &r.missing {
            if codes.contains(c) {
                println!("missing: {c} {k}");
            }
        }
    }
    for e in &r.errors {
        println!("error: {e}");
    }
    println!("{} error(s)", r.errors.len());
    if !r.errors.is_empty() {
        std::process::exit(1);
    }
}
