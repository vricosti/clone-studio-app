//! OmniVoice's Python environment through the engine's own path, on a data
//! root of your choice (never the app's), without its weights: uv found or
//! downloaded, `uv sync --frozen` of the sidecar project, then the sidecar's
//! imports (torch, torchaudio, omnivoice) and one `ping` over its JSON-lines
//! protocol. No model is loaded.
//!
//! ```sh
//! cargo run -p cs-engine --example pyenv_smoke -- <data root>
//! ```

use cs_engine::{CancellationToken, Engine, EngineOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Instant;

#[tokio::main]
async fn main() {
    let Some(root) = std::env::args().nth(1).map(PathBuf::from) else {
        eprintln!("usage: pyenv_smoke <data root>");
        std::process::exit(2);
    };
    let engine = Engine::new(&root, EngineOptions::default());
    let env = engine.python_env();
    let t = Instant::now();
    env.ensure(&|l| println!("  {l}"), &CancellationToken::new())
        .await
        .expect("environment");
    println!("environment ready in {:.0} s", t.elapsed().as_secs_f64());
    let script = env.write_server_script().await.expect("server script");
    let python = env.python_path();

    let t = Instant::now();
    let out = Command::new(&python)
        .args([
            "-I",
            "-c",
            "import torch, torchaudio, omnivoice; \
             print('torch', torch.__version__, 'torchaudio', torchaudio.__version__, \
             'omnivoice', getattr(omnivoice, '__version__', '?'), \
             'cuda', torch.cuda.is_available())",
        ])
        .output()
        .expect("python");
    println!(
        "imports in {:.1} s: {} {}",
        t.elapsed().as_secs_f64(),
        String::from_utf8_lossy(&out.stdout).trim(),
        if out.status.success() {
            String::new()
        } else {
            String::from_utf8_lossy(&out.stderr).into_owned()
        }
    );

    let mut child = Command::new(&python)
        .args(["-I", "-B"])
        .arg(&script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("sidecar");
    let mut stdin = child.stdin.take().expect("stdin");
    let mut lines = BufReader::new(child.stdout.take().expect("stdout")).lines();
    println!("sidecar: {}", lines.next().expect("hello").expect("line"));
    writeln!(stdin, r#"{{"id":1,"op":"ping"}}"#).expect("write");
    println!("sidecar: {}", lines.next().expect("ping").expect("line"));
    drop(stdin);
    println!(
        "sidecar exited on stdin EOF: {}",
        child.wait().expect("wait")
    );
}
