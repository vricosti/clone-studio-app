/****************************************************************************
**
** Copyright (C) 2026 Vince Ricosti
** Contact: https://github.com/vricosti/clone-studio-app
**
** This file is part of Clone Studio.
**
** $CS_BEGIN_LICENSE:AGPL$
** Commercial License Usage
** Licensees holding a valid commercial Clone Studio license may use this
** file in accordance with the commercial license agreement provided with
** the Software or, alternatively, in accordance with the terms contained
** in a written agreement between you and the copyright holder. For
** licensing terms and conditions see the file COMMERCIAL.md.
**
** GNU Affero General Public License Usage
** Alternatively, this file may be used under the terms of the GNU Affero
** General Public License version 3 as published by the Free Software
** Foundation and appearing in the file LICENSE included in the packaging
** of this file. Please review the following information to ensure the
** GNU Affero General Public License version 3 requirements will be met:
** https://www.gnu.org/licenses/agpl-3.0.html.
**
** SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-CloneStudio-Commercial
** $CS_END_LICENSE$
**
****************************************************************************/

//! The pseudo-terminal session against a real pseudo-terminal and a fake
//! program: no vendor CLI, no network, nothing to install.
//!
//! The fake program is this test binary itself, started again with
//! [`FAKE_ENV`] set and asked to run only [`fake_program`]: cargo gives an
//! integration test no other executable of the package to run. It draws a
//! numbered menu, reads keys in raw mode and redraws, as the real ones do.

use std::ffi::OsString;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cs_agent::cli::process::Spawn;
use cs_agent::cli::pty::{Key, PtyEnd, PtyError, PtyOptions, PtySession, PtySnapshot};

/// Set for the fake program: which one to be.
const FAKE_ENV: &str = "CS_PTY_FAKE_PROGRAM";
const LABELS: [&str; 3] = ["First method", "Second method", "Third method"];
/// Generous: a loaded machine starts a process slowly.
const WAIT: Duration = Duration::from_secs(30);

/// Not a test: the fake terminal program (see the module doc). Without the
/// variable it does nothing, so running the ignored tests is harmless.
#[test]
#[ignore = "the fake program the pty tests start; not a test"]
fn fake_program() {
    let Ok(mode) = std::env::var(FAKE_ENV) else {
        return;
    };
    std::process::exit(fake::run(&mode));
}

mod fake {
    use super::{FAKE_ENV, LABELS};
    use crossterm::cursor::MoveTo;
    use crossterm::event::{self, Event, KeyCode, KeyEventKind};
    use crossterm::style::Print;
    use crossterm::terminal::{self, Clear, ClearType};
    use crossterm::{execute, queue};
    use std::io::Write;
    use std::process::Stdio;
    use std::time::Duration;

    pub fn run(mode: &str) -> i32 {
        match mode {
            "menu" => menu().unwrap_or(90),
            "sleep" => {
                say("ready");
                sleep_forever()
            }
            "nap" => {
                std::thread::sleep(Duration::from_secs(15));
                0
            }
            // A child of its own: what a stop must also kill. `leave` then
            // ends by itself, leaving the child (which ends a little later).
            "tree" | "leave" => {
                let child = std::env::current_exe().and_then(|exe| {
                    let mut cmd = std::process::Command::new(exe);
                    cmd.args(std::env::args_os().skip(1))
                        .env(FAKE_ENV, if mode == "tree" { "sleep" } else { "nap" })
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null());
                    // DETACHED_PROCESS: without the console, so that only
                    // the job reaches it, not the pseudo-console's close.
                    #[cfg(windows)]
                    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0000_0008);
                    cmd.spawn()
                });
                match child {
                    Ok(child) => say(&format!("child {} end", child.id())),
                    Err(_) => return 91,
                }
                if mode == "leave" {
                    return 0;
                }
                sleep_forever()
            }
            "flood" => {
                let line = [b'x'; 100];
                let mut out = std::io::stdout();
                loop {
                    if out
                        .write_all(&line)
                        .and_then(|()| out.write_all(b"\r\n"))
                        .is_err()
                    {
                        return 0;
                    }
                }
            }
            _ => 92,
        }
    }

    fn say(text: &str) {
        let mut out = std::io::stdout();
        let _ = execute!(out, Print(text), Print("\r\n"));
    }

    fn sleep_forever() -> i32 {
        loop {
            std::thread::sleep(Duration::from_secs(60));
        }
    }

    fn draw(out: &mut impl Write, selected: usize, typed: &str) -> std::io::Result<()> {
        queue!(
            out,
            MoveTo(0, 0),
            Clear(ClearType::All),
            Print("Select login method:")
        )?;
        for (i, label) in LABELS.iter().enumerate() {
            let marker = if i == selected { '>' } else { ' ' };
            queue!(
                out,
                MoveTo(0, 2 + i as u16),
                Print(format!("{marker} {}. {label}", i + 1))
            )?;
        }
        if !typed.is_empty() {
            queue!(out, MoveTo(0, 6), Print(format!("typed: {typed}")))?;
        }
        out.flush()
    }

    /// The exit code is the number chosen.
    fn menu() -> std::io::Result<i32> {
        let mut out = std::io::stdout();
        terminal::enable_raw_mode()?;
        let mut selected = 0usize;
        let mut typed = String::new();
        loop {
            draw(&mut out, selected, &typed)?;
            let Event::Key(key) = event::read()? else {
                continue;
            };
            if key.kind != KeyEventKind::Press {
                continue;
            }
            match key.code {
                KeyCode::Up => selected = selected.saturating_sub(1),
                KeyCode::Down => selected = (selected + 1).min(LABELS.len() - 1),
                KeyCode::Char(c) => match c.to_digit(10) {
                    Some(d) if (1..=LABELS.len() as u32).contains(&d) => selected = d as usize - 1,
                    _ => typed.push(c),
                },
                KeyCode::Backspace => {
                    typed.pop();
                }
                KeyCode::Esc => {
                    terminal::disable_raw_mode()?;
                    return Ok(0);
                }
                KeyCode::Enter => {
                    terminal::disable_raw_mode()?;
                    execute!(
                        out,
                        MoveTo(0, 8),
                        Print(format!("chosen: {}", selected + 1)),
                        Print("\r\n")
                    )?;
                    return Ok(selected as i32 + 1);
                }
                _ => {}
            }
        }
    }
}

fn fake(mode: &str) -> Spawn {
    let mut env: Vec<(OsString, OsString)> = std::env::vars_os().collect();
    env.push((FAKE_ENV.into(), mode.into()));
    Spawn {
        program: std::env::current_exe().expect("the test binary's own path"),
        args: ["fake_program", "--exact", "--ignored", "--nocapture"]
            .map(OsString::from)
            .to_vec(),
        env,
        cwd: std::env::temp_dir(),
        stdin: None,
    }
}

async fn start(mode: &str, opts: PtyOptions) -> PtySession {
    PtySession::start(&fake(mode), opts, None, "fake")
        .await
        .expect("the fake program starts in a pseudo-terminal")
}

/// Waits for a screen that satisfies `ready`. The screen printed on failure
/// is the fake program's.
async fn until(session: &PtySession, ready: impl Fn(&PtySnapshot) -> bool) -> PtySnapshot {
    let deadline = Instant::now() + WAIT;
    let mut snapshot = session.snapshot();
    loop {
        if ready(&snapshot) {
            return snapshot;
        }
        assert!(
            Instant::now() < deadline,
            "not reached; ended: {:?}; screen:\n{}",
            snapshot.ended,
            snapshot.lines.join("\n")
        );
        snapshot = session
            .changed(snapshot.revision, Duration::from_millis(500))
            .await;
    }
}

fn selected(snapshot: &PtySnapshot) -> Vec<u32> {
    snapshot
        .options
        .iter()
        .filter(|o| o.selected)
        .map(|o| o.number)
        .collect()
}

fn alive(pid: u32) -> bool {
    cs_engine::children::identity(pid).is_some()
}

async fn gone(pid: u32) {
    let deadline = Instant::now() + WAIT;
    while alive(pid) {
        assert!(Instant::now() < deadline, "process {pid} is still running");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The id the `tree` program prints for the child it started.
fn child_pid(snapshot: &PtySnapshot) -> Option<u32> {
    snapshot.lines.iter().find_map(|l| {
        l.trim()
            .strip_prefix("child ")?
            .strip_suffix(" end")?
            .parse()
            .ok()
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_menu_is_mirrored_and_keys_reach_the_program() {
    let session = start("menu", PtyOptions::default()).await;
    let first = until(&session, |s| s.options.len() == 3 && selected(s) == [1]).await;
    assert_eq!(
        first
            .options
            .iter()
            .map(|o| (o.number, o.label.as_str()))
            .collect::<Vec<_>>(),
        vec![(1, LABELS[0]), (2, LABELS[1]), (3, LABELS[2])]
    );
    assert!(first.lines.iter().any(|l| l == "Select login method:"));
    assert_eq!(first.ended, None);

    // Nothing changes while nothing is pressed.
    let idle = session
        .changed(session.snapshot().revision, Duration::from_millis(300))
        .await;
    assert_eq!(selected(&idle), [1]);

    session.send_key(Key::Down).await.expect("Down is sent");
    until(&session, |s| selected(s) == [2]).await;
    session.send_key(Key::Down).await.expect("Down is sent");
    until(&session, |s| selected(s) == [3]).await;
    session.send_key(Key::Up).await.expect("Up is sent");
    until(&session, |s| selected(s) == [2]).await;
    session
        .send_key(Key::Char('1'))
        .await
        .expect("a digit is sent");
    until(&session, |s| selected(s) == [1]).await;

    session.send_text("code-xyz").await.expect("text is sent");
    until(&session, |s| s.lines.iter().any(|l| l == "typed: code-xyz")).await;
    session
        .send_key(Key::Backspace)
        .await
        .expect("Backspace is sent");
    until(&session, |s| s.lines.iter().any(|l| l == "typed: code-xy")).await;

    session.send_key(Key::Down).await.expect("Down is sent");
    until(&session, |s| selected(s) == [2]).await;
    session.send_key(Key::Enter).await.expect("Enter is sent");
    let last = until(&session, |s| s.ended.is_some()).await;
    assert_eq!(last.ended, Some(PtyEnd::Exited(Some(2))));
    assert!(
        last.lines.iter().any(|l| l == "chosen: 2"),
        "the last output is on the final screen:\n{}",
        last.lines.join("\n")
    );
    assert_eq!(session.send_key(Key::Enter).await, Err(PtyError::Ended));
    assert_eq!(
        session
            .send_text(&"x".repeat(cs_agent::cli::pty::MAX_TEXT_BYTES + 1))
            .await,
        Err(PtyError::TooLong)
    );
    // The program's text is in neither Debug.
    let debug = format!("{last:?} {session:?}");
    assert!(
        !debug.contains("method") && !debug.contains("chosen"),
        "{debug}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_kills_the_program_and_what_it_started() {
    let data = tempfile::tempdir().expect("a temporary folder");
    let registry = Arc::new(cs_engine::children::ChildRegistry::in_data_dir(data.path()));
    let session = PtySession::start(
        &fake("tree"),
        PtyOptions::default(),
        Some(&registry),
        "fake",
    )
    .await
    .expect("the fake program starts in a pseudo-terminal");
    let pid = session.pid().expect("a process id");
    let shown = until(&session, |s| child_pid(s).is_some()).await;
    let child = child_pid(&shown).expect("the child's id");
    assert!(alive(pid) && alive(child));
    session.stop();
    let last = until(&session, |s| s.ended.is_some()).await;
    assert_eq!(last.ended, Some(PtyEnd::Stopped));
    gone(pid).await;
    gone(child).await;
    assert_eq!(session.send_key(Key::Enter).await, Err(PtyError::Ended));
    // Stopping twice is nothing.
    session.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dropping_the_session_kills_the_program_and_what_it_started() {
    let session = start("tree", PtyOptions::default()).await;
    let pid = session.pid().expect("a process id");
    let shown = until(&session, |s| child_pid(s).is_some()).await;
    let child = child_pid(&shown).expect("the child's id");
    assert!(alive(pid) && alive(child));
    drop(session);
    gone(pid).await;
    gone(child).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_normal_end_kills_what_the_program_left_unless_asked_to_keep_it() {
    let session = start("leave", PtyOptions::default()).await;
    let last = until(&session, |s| s.ended.is_some()).await;
    assert_eq!(last.ended, Some(PtyEnd::Exited(Some(0))));
    gone(child_pid(&last).expect("the child's id")).await;

    // Windows only: on Unix the terminal's end hangs up (SIGHUP) what is
    // still attached to it, kept or not.
    #[cfg(windows)]
    {
        let opts = PtyOptions {
            keep_survivors: true,
            ..PtyOptions::default()
        };
        let session = start("leave", opts).await;
        let last = until(&session, |s| s.ended.is_some()).await;
        assert_eq!(last.ended, Some(PtyEnd::Exited(Some(0))));
        let child = child_pid(&last).expect("the child's id");
        drop(session);
        tokio::time::sleep(Duration::from_millis(500)).await;
        // It ends by itself a few seconds later.
        assert!(alive(child), "the survivor was let go");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_lifetime_kills_the_program() {
    let opts = PtyOptions {
        lifetime: Duration::from_secs(3),
        ..PtyOptions::default()
    };
    let session = start("sleep", opts).await;
    let pid = session.pid().expect("a process id");
    until(&session, |s| s.lines.iter().any(|l| l == "ready")).await;
    let last = until(&session, |s| s.ended.is_some()).await;
    assert_eq!(last.ended, Some(PtyEnd::TimedOut));
    gone(pid).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_flooding_program_is_read_no_faster_than_the_cap_and_can_be_stopped() {
    let opts = PtyOptions {
        cols: 40,
        rows: 5,
        max_bytes_per_sec: 4096,
        ..PtyOptions::default()
    };
    let session = start("flood", opts).await;
    let pid = session.pid().expect("a process id");
    let started = Instant::now();
    until(&session, |s| s.lines.iter().any(|l| l.contains("xxxx"))).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let snapshot = session.snapshot();
    // One window of the cap per second begun, plus the read that passes it.
    let read = session.bytes_read();
    let allowed = (started.elapsed().as_secs() + 2) * 4096 + 4096;
    assert!(read <= allowed, "{read} bytes read, {allowed} allowed");
    assert_eq!(snapshot.ended, None);
    session.stop();
    let last = until(&session, |s| s.ended.is_some()).await;
    assert_eq!(last.ended, Some(PtyEnd::Stopped));
    gone(pid).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_program_that_does_not_exist_is_an_error() {
    let mut spawn = fake("menu");
    spawn.program = std::env::temp_dir().join("cs-pty-test-no-such-program");
    let error = PtySession::start(&spawn, PtyOptions::default(), None, "fake")
        .await
        .expect_err("nothing to start");
    assert!(matches!(error, PtyError::Start { .. }), "{error:?}");
}
