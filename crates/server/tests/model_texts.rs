//! What the model reads of the tools does not change by accident: the tool
//! list (names, descriptions, schemas) and the workflows' descriptions
//! (those built without a host) are compared with fixtures. Moving
//! a text to `crates/lang/files/model/` must leave it byte for byte; a
//! deliberate change of wording rewrites the fixture
//! (`UPDATE_FIXTURES=1 cargo test -p cs-server --test model_texts`).
//! macOS only: the file manager's name differs per platform.

#![cfg(target_os = "macos")]

use std::path::Path;

fn compare(name: &str, value: serde_json::Value) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/model_texts")
        .join(name);
    let now = serde_json::to_string_pretty(&value).unwrap() + "\n";
    if std::env::var_os("UPDATE_FIXTURES").is_some() || !path.exists() {
        std::fs::write(&path, &now).unwrap();
        return;
    }
    let was = std::fs::read_to_string(&path).unwrap();
    if was != now {
        let line = was
            .lines()
            .zip(now.lines())
            .position(|(a, b)| a != b)
            .unwrap_or(0);
        panic!(
            "{name} changed at line {}:\nwas: {}\nnow: {}",
            line + 1,
            was.lines().nth(line).unwrap_or(""),
            now.lines().nth(line).unwrap_or("")
        );
    }
}

#[test]
fn the_tool_list_is_unchanged() {
    let tools = cs_server::tools::tool_list();
    compare("tool_list.json", serde_json::to_value(&tools).unwrap());
}

#[test]
fn the_workflow_descriptions_are_unchanged() {
    use cs_server::workflows::{
        WorkflowDef, audio_workbench, browse_directory, clone_voice, isolate_voices,
        open_discussion, open_files,
    };
    let defs: [&dyn WorkflowDef; 6] = [
        &clone_voice::Def,
        &isolate_voices::Def,
        &browse_directory::Def,
        &audio_workbench::Def,
        &open_files::Def,
        &open_discussion::Def,
    ];
    let list: Vec<serde_json::Value> = defs
        .iter()
        .map(|d| {
            serde_json::json!({
                "name": d.name(),
                "description": d.description(),
                "args": d.args_help(),
            })
        })
        .collect();
    compare("workflows.json", serde_json::Value::Array(list));
}
