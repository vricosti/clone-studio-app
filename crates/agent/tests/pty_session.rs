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
            // A sign-in screen: a menu moved by the arrows only, then a
            // link and a prompt that reads lines. `stuck`: its menu does
            // not move. `plain`: numbered lines without a marker and a
            // prompt that reads a line.
            "signin" => signin(true).unwrap_or(90),
            "stuck" => signin(false).unwrap_or(90),
            "plain" => plain().unwrap_or(90),
            // Numbered lines without a marker where the digit alone is
            // the choice, then a prompt that reads lines.
            "instant" => instant().unwrap_or(90),
            // Coloured rows, one colour sequence written in two pieces.
            "colours" => colours().unwrap_or(90),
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

    fn colours() -> std::io::Result<i32> {
        use crossterm::style::{Attribute, Color, SetAttribute, SetForegroundColor};
        let mut out = std::io::stdout();
        // No space next to a change of colour: a pseudo-console may draw a
        // blank in the colour before or after it, where it does not show.
        // The first command also turns on the console's own reading of
        // escape sequences, which the raw writes below rely on.
        execute!(
            out,
            SetAttribute(Attribute::Reset),
            SetForegroundColor(Color::DarkRed),
            Print("red"),
            SetAttribute(Attribute::Reset),
            Print(".plain."),
            SetAttribute(Attribute::Bold),
            Print("bold"),
            SetAttribute(Attribute::Reset),
            Print("\r\n"),
            SetForegroundColor(Color::AnsiValue(196)),
            Print("cube"),
            SetAttribute(Attribute::Reset),
            Print("\r\n"),
            SetAttribute(Attribute::Reverse),
            Print("inverse"),
            SetAttribute(Attribute::Reset),
            Print("\r\n")
        )?;
        out.write_all(b"\x1b[38;2;10;2")?;
        out.flush()?;
        std::thread::sleep(Duration::from_millis(150));
        out.write_all(b"00;90mtrue\x1b[0m\r\n")?;
        out.flush()?;
        say("ready");
        Ok(sleep_forever())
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

    /// Prints each line read as `received <n>: <line>`; ends at `quit`.
    fn read_lines(out: &mut impl Write) -> std::io::Result<i32> {
        let mut n = 0;
        loop {
            let mut line = String::new();
            if std::io::stdin().read_line(&mut line)? == 0 {
                return Ok(93);
            }
            let line = line.trim_end_matches(['\r', '\n']);
            if line == "quit" {
                return Ok(0);
            }
            n += 1;
            execute!(out, Print(format!("\r\nreceived {n}: {line}\r\n")))?;
        }
    }

    /// A menu that takes the arrows and Enter, never a digit (`moves`
    /// false: not the arrows either), then a link on the vendor's host
    /// after one that is not, and a prompt.
    fn signin(moves: bool) -> std::io::Result<i32> {
        let mut out = std::io::stdout();
        terminal::enable_raw_mode()?;
        let mut selected = 0usize;
        loop {
            draw(&mut out, selected, "")?;
            let Event::Key(key) = event::read()? else {
                continue;
            };
            if key.kind != KeyEventKind::Press {
                continue;
            }
            match key.code {
                KeyCode::Up if moves => selected = selected.saturating_sub(1),
                KeyCode::Down if moves => selected = (selected + 1).min(LABELS.len() - 1),
                KeyCode::Enter => break,
                _ => {}
            }
        }
        terminal::disable_raw_mode()?;
        execute!(
            out,
            MoveTo(0, 0),
            Clear(ClearType::All),
            Print(format!("chosen: {}\r\n", selected + 1)),
            Print("Help: https://elsewhere.example.org/help\r\n"),
            Print("Open https://login.example.org/oauth?state=abc\r\n"),
            Print("Paste the code: ")
        )?;
        read_lines(&mut out)
    }

    fn plain() -> std::io::Result<i32> {
        let mut out = std::io::stdout();
        execute!(
            out,
            Print("1. Alpha\r\n"),
            Print("2. Beta\r\n"),
            Print("Choice: ")
        )?;
        read_lines(&mut out)
    }

    fn instant() -> std::io::Result<i32> {
        let mut out = std::io::stdout();
        terminal::enable_raw_mode()?;
        execute!(out, Print("1. Alpha\r\n"), Print("2. Beta\r\n"))?;
        let chosen = loop {
            let Event::Key(key) = event::read()? else {
                continue;
            };
            if key.kind != KeyEventKind::Press {
                continue;
            }
            if let KeyCode::Char(c @ ('1' | '2')) = key.code {
                break c;
            }
        };
        terminal::disable_raw_mode()?;
        execute!(
            out,
            MoveTo(0, 0),
            Clear(ClearType::All),
            Print(format!("chosen: {chosen}\r\n")),
            Print("Paste the code: ")
        )?;
        read_lines(&mut out)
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
                // Control with a letter arrives as a key of its own, not
                // as an interrupt: shown apart from the letter typed.
                KeyCode::Char(c) if key.modifiers.contains(event::KeyModifiers::CONTROL) => {
                    typed.push('^');
                    typed.push(c.to_ascii_uppercase());
                }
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

// ------------------------------------------------- the mirrored sign-in

use cs_agent::cli::mirror::{Mirror, MirrorError, MirrorKey, MirrorView};
use cs_agent::cli::signin::TerminalSpec;

const SPEC: TerminalSpec = TerminalSpec {
    args: &[],
    hosts: &["login.example.org"],
    opens_browser: false,
};
const LINK: &str = "https://login.example.org/oauth?state=abc";

async fn mirror(mode: &str, spec: TerminalSpec) -> Mirror {
    Mirror::start(&fake(mode), spec, None)
        .await
        .expect("the fake program starts in a pseudo-terminal")
}

async fn shows(mirror: &Mirror, ready: impl Fn(&MirrorView) -> bool) -> MirrorView {
    let deadline = Instant::now() + WAIT;
    let mut view = mirror.view();
    loop {
        if ready(&view) {
            return view;
        }
        assert!(
            Instant::now() < deadline,
            "not reached; screen:\n{}",
            view.lines.join("\n")
        );
        view = mirror
            .changed(view.revision, Duration::from_millis(500))
            .await;
    }
}

fn has(view: &MirrorView, line: &str) -> bool {
    view.lines.iter().any(|l| l == line)
}

fn marked(view: &MirrorView) -> Vec<u32> {
    view.options
        .iter()
        .filter(|o| o.selected)
        .map(|o| o.number)
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_marked_menu_is_moved_with_the_arrows_then_confirmed() {
    let m = mirror("signin", SPEC).await;
    let first = shows(&m, |v| v.options.len() == 3 && marked(v) == [1]).await;
    assert_eq!(
        first
            .options
            .iter()
            .map(|o| (o.number, o.label.as_str()))
            .collect::<Vec<_>>(),
        vec![(1, LABELS[0]), (2, LABELS[1]), (3, LABELS[2])]
    );
    assert!(first.running && first.link.is_none() && !first.refused_link);
    assert_eq!(m.link_to_open(), None, "no link yet");
    assert_eq!(m.choose(9).await, Err(MirrorError::NoSuchOption));

    // The step's own keys.
    m.key(MirrorKey::Down).await.expect("Down is sent");
    shows(&m, |v| marked(v) == [2]).await;
    m.key(MirrorKey::Up).await.expect("Up is sent");
    shows(&m, |v| marked(v) == [1]).await;

    // This menu takes no digit: the third choice is reached by two Downs,
    // then Enter.
    m.choose(3).await.expect("the third choice is selected");
    let after = shows(&m, |v| has(v, "chosen: 3") && v.link.is_some()).await;
    // The link on the vendor's host, not the first one on the screen.
    assert_eq!(after.link.as_deref(), Some(LINK));
    assert_eq!(m.link().map(String::from).as_deref(), Some(LINK));
    // Opened by itself once in the session.
    assert_eq!(m.link_to_open().map(String::from).as_deref(), Some(LINK));
    assert_eq!(m.link_to_open(), None);

    // A text is typed once, followed by Enter; never an empty one, a
    // control character or several lines.
    assert_eq!(m.text("  ").await, Err(MirrorError::InvalidText));
    assert_eq!(m.text("a\nb").await, Err(MirrorError::InvalidText));
    assert_eq!(m.text("x\u{1b}[A").await, Err(MirrorError::InvalidText));
    m.text("  4/0Ab-cd_EF  ").await.expect("the code is sent");
    let got = shows(&m, |v| has(v, "received 1: 4/0Ab-cd_EF")).await;
    assert!(
        !got.lines.iter().any(|l| l.starts_with("received 2")),
        "sent once"
    );
    m.text("quit").await.expect("the last line is sent");
    let last = shows(&m, |v| !v.running).await;
    assert!(last.succeeded);
    assert!(!last.lines.iter().any(|l| l.starts_with("received 2")));
    assert_eq!(m.key(MirrorKey::Enter).await, Err(MirrorError::NotRunning));
    assert_eq!(m.text("late").await, Err(MirrorError::NotRunning));
    assert_eq!(m.choose(1).await, Err(MirrorError::NotRunning));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_menu_that_does_not_move_is_not_confirmed() {
    // The program opens the browser itself: the app never does.
    let spec = TerminalSpec {
        opens_browser: true,
        ..SPEC
    };
    let m = mirror("stuck", spec).await;
    shows(&m, |v| v.options.len() == 3 && marked(v) == [1]).await;
    assert_eq!(m.choose(2).await, Err(MirrorError::NotMoved));
    tokio::time::sleep(Duration::from_millis(300)).await;
    let view = m.view();
    assert!(view.running && marked(&view) == [1]);
    assert!(
        !view.lines.iter().any(|l| l.starts_with("chosen")),
        "Enter was not pressed"
    );
    // The choice the menu is on needs no move: Enter.
    m.choose(1).await.expect("the selected choice is confirmed");
    shows(&m, |v| has(v, "chosen: 1") && v.link.is_some()).await;
    assert_eq!(m.link_to_open(), None, "the program opens its page itself");
    assert!(m.link().is_some(), "the button still has it");
    m.stop();
    let last = shows(&m, |v| !v.running).await;
    assert!(!last.succeeded);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_number_that_is_only_shown_is_entered_once() {
    let m = mirror("plain", SPEC).await;
    let first = shows(&m, |v| v.options.len() == 2).await;
    assert!(marked(&first).is_empty());
    // The prompt reads a line: the number shows, the choices stay, so
    // Enter follows, once.
    m.choose(2).await.expect("the choice is made");
    shows(&m, |v| has(v, "received 1: 2")).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(!m.view().lines.iter().any(|l| l.starts_with("received 2")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_number_that_is_the_choice_gets_no_enter_after_it() {
    let m = mirror("instant", SPEC).await;
    let first = shows(&m, |v| v.options.len() == 2).await;
    assert!(marked(&first).is_empty());
    // The digit alone moves on: an Enter after it would answer the next
    // screen's prompt with an empty line.
    m.choose(2).await.expect("the choice is made");
    shows(&m, |v| has(v, "chosen: 2")).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(!m.view().lines.iter().any(|l| l.starts_with("received")));
    // The keys of the step still reach it.
    m.text("abc").await.expect("a text is sent");
    shows(&m, |v| has(v, "received 1: abc")).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_terminals_keys_text_and_paste_reach_the_program() {
    use cs_agent::cli::mirror::MirrorInput;
    let m = mirror("menu", SPEC).await;
    shows(&m, |v| marked(v) == [1]).await;
    // The arrows move the program's own selection.
    m.input(MirrorInput::Key(Key::Down)).await.expect("Down");
    shows(&m, |v| marked(v) == [2]).await;
    m.input(MirrorInput::Key(Key::Down)).await.expect("Down");
    shows(&m, |v| marked(v) == [3]).await;
    m.input(MirrorInput::Key(Key::Up)).await.expect("Up");
    shows(&m, |v| marked(v) == [2]).await;
    // Typed text arrives as typed, outside ASCII too.
    m.input(MirrorInput::Text("x\u{e9}".into()))
        .await
        .expect("text");
    shows(&m, |v| has(v, "typed: x\u{e9}")).await;
    m.input(MirrorInput::Key(Key::Backspace))
        .await
        .expect("Backspace");
    shows(&m, |v| has(v, "typed: x")).await;
    // A paste (the program did not ask for the markers): the same text.
    m.input(MirrorInput::Paste("y\u{e9}z".into()))
        .await
        .expect("paste");
    shows(&m, |v| has(v, "typed: xy\u{e9}z")).await;
    // Control+C is a key for the program: it is not ended by it.
    m.input(MirrorInput::Key(Key::Ctrl('c')))
        .await
        .expect("Ctrl+C");
    let view = shows(&m, |v| has(v, "typed: xy\u{e9}z^C")).await;
    assert!(view.running);
    // A new size is taken while it runs.
    m.resize(90, 24).expect("the size");
    // Enter confirms what the arrows selected.
    m.input(MirrorInput::Key(Key::Enter)).await.expect("Enter");
    shows(&m, |v| has(v, "chosen: 2") || !v.running).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn escape_reaches_the_program() {
    // The fake menu ends with code 0 on Escape.
    let m = mirror("menu", SPEC).await;
    shows(&m, |v| v.options.len() >= 2).await;
    m.key(MirrorKey::Escape).await.expect("Escape is sent");
    let end = shows(&m, |v| !v.running).await;
    assert!(!end.running);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_coloured_screen_is_mirrored_with_its_runs() {
    use cs_agent::cli::screen::{Color, Style, StyleRun};
    let m = mirror("colours", SPEC).await;
    let view = shows(&m, |v| has(v, "ready")).await;
    assert_eq!(view.styles.len(), view.lines.len());
    let runs = |line: &str| -> Vec<StyleRun> {
        let row = view
            .lines
            .iter()
            .position(|l| l == line)
            .unwrap_or_else(|| panic!("no row {line:?}"));
        view.styles[row].clone()
    };
    let run = |len: u16, style: Style| StyleRun { len, style };
    let fg = |fg: Color| Style {
        fg,
        ..Style::default()
    };
    assert_eq!(
        runs("red.plain.bold"),
        [
            run(3, fg(Color::Ansi(1))),
            run(7, Style::default()),
            run(
                4,
                Style {
                    bold: true,
                    ..Style::default()
                }
            ),
        ]
    );
    assert_eq!(runs("cube"), [run(4, fg(Color::Rgb(255, 0, 0)))]);
    assert_eq!(
        runs("inverse"),
        [run(
            7,
            Style {
                inverse: true,
                ..Style::default()
            }
        )]
    );
    // The sequence written in two pieces is one colour.
    assert_eq!(runs("true"), [run(4, fg(Color::Rgb(10, 200, 90)))]);
    assert!(runs("ready").is_empty());
    m.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mirror_that_cannot_start_is_an_error() {
    let mut spawn = fake("signin");
    spawn.program = std::env::temp_dir().join("cs-pty-test-no-such-program");
    let error = Mirror::start(&spawn, SPEC, None)
        .await
        .expect_err("nothing to start");
    assert!(matches!(error, PtyError::Start { .. }), "{error:?}");
}
