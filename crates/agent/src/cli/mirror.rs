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

//! A vendor program's own sign-in screen, mirrored: the program runs in a
//! pseudo-terminal ([`super::pty`]) and the sign-in step shows what it
//! shows and presses its keys on the user's clicks.
//!
//! [`read`] turns a screen into what the step shows: the rows cropped to
//! the stage's terminal block with how each is drawn (colours and
//! attributes, as data: [`StyleRun`]), the numbered choices, and the one link the
//! app may open (the vendor's hosts, [`super::signin::allowed_link`]).
//! [`Mirror`] is the running program with the user's controls: a numbered
//! choice, Up, Down, Escape, Enter, and a text followed by Enter (the code
//! the vendor's page gave).
//!
//! **How a numbered choice is chosen**, decided from the screen alone (no
//! vendor's word is read). One call both selects and confirms, as the
//! user would in the program's terminal:
//!
//! - the screen marks one choice as selected (a marker before its number,
//!   or reverse video): the menu is moved with Up or Down, once per row
//!   between the selected choice and the wanted one, the screen is read
//!   again, and Enter is pressed only when it marks the wanted choice.
//!   Otherwise nothing is confirmed ([`MirrorError::NotMoved`]);
//! - it marks none: the number is typed and the screen is read once it
//!   is still. The same choices are still offered (the number was only
//!   shown, or it moved a selection): Enter is pressed. They are gone
//!   (the number alone was the choice): nothing more is sent, so no Enter
//!   reaches the screen that followed. The screen did not react at all:
//!   nothing is confirmed ([`MirrorError::NotMoved`]).
//!
//! **Everything here is another program's data or the user's typing**: the
//! rows, the labels, the link and the text sent are never logged, and the
//! `Debug` of these types prints none of them.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::process::Spawn;
use super::pty::{Key, PtyEnd, PtyError, PtyOptions, PtySession, PtySnapshot};
use super::screen::{MenuOption, StyleRun};
use super::signin::{TerminalSpec, allowed_link};
use cs_engine::children::ChildRegistry;

/// The terminal given to the program: inside the stage block's bounds.
pub const COLS: u16 = 100;
pub const ROWS: u16 = 30;
/// The stage's terminal block takes this much; a screen is cropped to it.
pub const MAX_ROWS: usize = 40;
pub const MAX_COLS: usize = 160;
/// Choices offered as buttons at most, and the longest label shown.
pub const MAX_OPTIONS: usize = 12;
pub const MAX_LABEL_CHARS: usize = 200;
/// The longest text sent to the program (a pasted code).
pub const MAX_TEXT_CHARS: usize = 4096;
/// How long a mirrored sign-in may stay open, whatever happens to the
/// stage: then the program and what it started are killed.
pub const LIFETIME: Duration = Duration::from_secs(15 * 60);
/// How long the screen is given to react to one arrow key.
const KEY_WAIT: Duration = Duration::from_millis(400);
/// How long the menu may take to show the wanted choice as selected.
const MOVE_WAIT: Duration = Duration::from_secs(2);

/// A numbered choice on the screen, with the program's own words.
#[derive(Clone, PartialEq, Eq)]
pub struct MirrorOption {
    pub number: u32,
    pub label: String,
    pub selected: bool,
}

impl std::fmt::Debug for MirrorOption {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The label is the program's text: not printed.
        f.debug_struct("MirrorOption")
            .field("number", &self.number)
            .field("selected", &self.selected)
            .finish_non_exhaustive()
    }
}

/// What the mirrored program shows now, as the sign-in step shows it.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct MirrorView {
    /// The rows, at most [`MAX_ROWS`] of [`MAX_COLS`] characters, the
    /// blank ones at the bottom removed.
    pub lines: Vec<String>,
    /// How each row is drawn: one list of runs per row of `lines`, their
    /// lengths in characters of that row, never past its end; a plain row
    /// has none.
    pub styles: Vec<Vec<StyleRun>>,
    /// The cursor (row, column) when the program shows it inside the
    /// bounds.
    pub cursor: Option<(u16, u16)>,
    pub options: Vec<MirrorOption>,
    /// The first link on the screen the app may open.
    pub link: Option<String>,
    /// Where that link is written: (row, column, length) per row it
    /// spans, in characters. Empty when it is not found as written.
    pub link_cells: Vec<(u16, u16, u16)>,
    /// The screen shows links, none of which the app may open.
    pub refused_link: bool,
    pub running: bool,
    /// It ended by itself with a zero exit code.
    pub succeeded: bool,
    /// Grows with every change: what [`Mirror::changed`] takes.
    pub revision: u64,
}

impl std::fmt::Debug for MirrorView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Counts and flags only: the text is the program's.
        f.debug_struct("MirrorView")
            .field("lines", &self.lines.len())
            .field("options", &self.options.len())
            .field("link", &self.link.is_some())
            .field("refused_link", &self.refused_link)
            .field("running", &self.running)
            .field("succeeded", &self.succeeded)
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

impl MirrorView {
    /// Something to read: a row that is not blank.
    pub fn readable(&self) -> bool {
        self.lines.iter().any(|l| !l.trim().is_empty())
    }
}

/// The choices offered: those inside the rows shown, each number once (the
/// first line that carries it), with a label.
fn menu(snapshot: &PtySnapshot) -> Vec<&MenuOption> {
    let mut seen = std::collections::HashSet::new();
    snapshot
        .options
        .iter()
        .filter(|o| usize::from(o.row) < MAX_ROWS && !o.label.trim().is_empty())
        .filter(|o| seen.insert(o.number))
        .take(MAX_OPTIONS)
        .collect()
}

/// `snapshot` as the step shows it; `hosts`: the vendor's sign-in hosts.
pub fn read(snapshot: &PtySnapshot, hosts: &[&str]) -> MirrorView {
    let mut lines: Vec<String> = snapshot
        .lines
        .iter()
        .take(MAX_ROWS)
        .map(|l| l.chars().take(MAX_COLS).collect())
        .collect();
    while lines.last().is_some_and(|l: &String| l.trim().is_empty()) {
        lines.pop();
    }
    let styles = lines
        .iter()
        .zip(
            snapshot
                .styles
                .iter()
                .map(Some)
                .chain(std::iter::repeat(None)),
        )
        .map(|(line, runs)| crop_runs(runs.map_or(&[], Vec::as_slice), line.chars().count()))
        .collect();
    let cursor = (snapshot.cursor_visible
        && usize::from(snapshot.cursor.row) < MAX_ROWS
        && usize::from(snapshot.cursor.col) < MAX_COLS)
        .then_some((snapshot.cursor.row, snapshot.cursor.col));
    let link_cells = snapshot
        .urls
        .iter()
        .find(|u| allowed_link(u, hosts).is_some())
        .map(|u| link_cells(&lines, u))
        .unwrap_or_default();
    let link = snapshot
        .urls
        .iter()
        .find_map(|u| allowed_link(u, hosts))
        .map(String::from);
    MirrorView {
        link_cells,
        lines,
        styles,
        cursor,
        options: menu(snapshot)
            .into_iter()
            .map(|o| MirrorOption {
                number: o.number,
                label: o.label.chars().take(MAX_LABEL_CHARS).collect(),
                selected: o.selected,
            })
            .collect(),
        refused_link: link.is_none() && !snapshot.urls.is_empty(),
        link,
        running: snapshot.ended.is_none(),
        succeeded: snapshot.ended == Some(PtyEnd::Exited(Some(0))),
        revision: snapshot.revision,
    }
}

/// Where `url` is written in `lines`: from its first character, row after
/// row when it runs to the end of one and goes on after the indent of the
/// next. Nothing when no place holds all of it.
fn link_cells(lines: &[String], url: &str) -> Vec<(u16, u16, u16)> {
    let url: Vec<char> = url.chars().collect();
    let rows: Vec<Vec<char>> = lines
        .iter()
        .map(|l| l.trim_end().chars().collect())
        .collect();
    let Some(first) = url.first() else {
        return Vec::new();
    };
    for (r, row) in rows.iter().enumerate() {
        for c in (0..row.len()).filter(|c| row[*c] == *first) {
            let mut cells = Vec::new();
            let (mut at, mut row_at, mut col) = (0, r, c);
            while let Some(row) = rows.get(row_at) {
                let rest = &row[col.min(row.len())..];
                let n = rest
                    .iter()
                    .zip(&url[at..])
                    .take_while(|(a, b)| a == b)
                    .count();
                if n == 0 {
                    break;
                }
                // Inside the block's bounds: the casts cannot truncate.
                cells.push((row_at as u16, col as u16, n as u16));
                at += n;
                if at == url.len() {
                    return cells;
                }
                if n < rest.len() {
                    break;
                }
                row_at += 1;
                col = rows.get(row_at).map_or(0, |next| {
                    next.iter().take_while(|x| x.is_whitespace()).count()
                });
            }
        }
    }
    Vec::new()
}

/// `runs` cut to the first `chars` characters of their row.
fn crop_runs(runs: &[StyleRun], chars: usize) -> Vec<StyleRun> {
    let mut left = chars;
    let mut out = Vec::new();
    for run in runs {
        let len = usize::from(run.len).min(left);
        if len == 0 {
            break;
        }
        left -= len;
        out.push(StyleRun {
            // Not more than the run's own length.
            len: len as u16,
            style: run.style,
        });
    }
    out
}

/// What the user did on the mirrored terminal, to send to the program as
/// a terminal would. Never logged: the `Debug` prints no content.
#[derive(Clone, PartialEq, Eq)]
pub enum MirrorInput {
    Key(Key),
    /// Characters typed.
    Text(String),
    /// A pasted text.
    Paste(String),
}

impl std::fmt::Debug for MirrorInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Key(_) => "Key(..)",
            Self::Text(_) => "Text(..)",
            Self::Paste(_) => "Paste(..)",
        })
    }
}

/// The sizes the step may give the terminal.
pub const MIN_COLS: u16 = 40;
pub const MIN_ROWS: u16 = 10;

/// A key of the step's own buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirrorKey {
    Enter,
    Up,
    Down,
    /// Back one screen, in the programs that take it so.
    Escape,
}

/// Why a control did nothing. The messages hold no screen text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MirrorError {
    #[error("the program has ended")]
    NotRunning,
    #[error("no such choice on the screen")]
    NoSuchOption,
    #[error("the menu did not move to the choice")]
    NotMoved,
    #[error("not a text to send")]
    InvalidText,
    #[error("could not write to the program")]
    Write,
}

impl From<PtyError> for MirrorError {
    fn from(e: PtyError) -> Self {
        match e {
            PtyError::Ended => Self::NotRunning,
            PtyError::TooLong => Self::InvalidText,
            _ => Self::Write,
        }
    }
}

/// A vendor program's sign-in screen, running. Dropped or stopped, the
/// program and what it started are killed; when it ends by itself, what
/// it left running stays (the browser it opened).
pub struct Mirror {
    session: PtySession,
    spec: TerminalSpec,
    /// The link went to the browser by itself already (or never will: the
    /// program opens it).
    opened: AtomicBool,
}

impl std::fmt::Debug for Mirror {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mirror")
            .field("session", &self.session)
            .finish_non_exhaustive()
    }
}

impl Mirror {
    /// Starts `spawn` (the vendor's program with `spec.args`, its whole
    /// environment given) in a pseudo-terminal of [`COLS`] by [`ROWS`].
    pub async fn start(
        spawn: &Spawn,
        spec: TerminalSpec,
        registry: Option<&Arc<ChildRegistry>>,
    ) -> Result<Self, PtyError> {
        let opts = PtyOptions {
            cols: COLS,
            rows: ROWS,
            lifetime: LIFETIME,
            keep_survivors: true,
            ..PtyOptions::default()
        };
        let session = PtySession::start(spawn, opts, registry, "cli-sign-in-screen").await?;
        Ok(Self {
            session,
            spec,
            opened: AtomicBool::new(spec.opens_browser),
        })
    }

    pub fn view(&self) -> MirrorView {
        read(&self.session.snapshot(), self.spec.hosts)
    }

    /// Waits until the screen is no longer at revision `seen` (or the
    /// program ended), at most `timeout`, and returns it then.
    pub async fn changed(&self, seen: u64, timeout: Duration) -> MirrorView {
        read(&self.session.changed(seen, timeout).await, self.spec.hosts)
    }

    /// The link on the screen the app may open now (the vendor's hosts).
    pub fn link(&self) -> Option<url::Url> {
        self.session
            .snapshot()
            .urls
            .iter()
            .find_map(|u| allowed_link(u, self.spec.hosts))
    }

    /// The link to open by itself, once in the session, the first time one
    /// is on the screen; never when the program opens the browser itself.
    pub fn link_to_open(&self) -> Option<url::Url> {
        if self.opened.load(Ordering::SeqCst) {
            return None;
        }
        let link = self.link()?;
        (!self.opened.swap(true, Ordering::SeqCst)).then_some(link)
    }

    /// Selects the choice `number` of the screen (see the module doc).
    pub async fn choose(&self, number: u32) -> Result<(), MirrorError> {
        let snapshot = self.session.snapshot();
        if snapshot.ended.is_some() {
            return Err(MirrorError::NotRunning);
        }
        let options = menu(&snapshot);
        let target = options
            .iter()
            .position(|o| o.number == number)
            .ok_or(MirrorError::NoSuchOption)?;
        let marked: Vec<usize> = (0..options.len())
            .filter(|i| options[*i].selected)
            .collect();
        match marked.as_slice() {
            [] => {
                let offered = |s: &PtySnapshot| -> Vec<(u32, String)> {
                    menu(s)
                        .iter()
                        .map(|o| (o.number, o.label.clone()))
                        .collect()
                };
                let before = offered(&snapshot);
                for c in number.to_string().chars() {
                    self.session.send_key(Key::Char(c)).await?;
                }
                let mut now = self.session.changed(snapshot.revision, MOVE_WAIT).await;
                if now.revision == snapshot.revision && now.ended.is_none() {
                    return Err(MirrorError::NotMoved);
                }
                // Read once still: a screen being redrawn may show the
                // old choices for a moment.
                let deadline = Instant::now() + MOVE_WAIT;
                loop {
                    let next = self.session.changed(now.revision, KEY_WAIT).await;
                    let still = next.revision == now.revision;
                    now = next;
                    if still || now.ended.is_some() || Instant::now() >= deadline {
                        break;
                    }
                }
                if now.ended.is_some() || offered(&now) != before {
                    return Ok(());
                }
                Ok(self.session.send_key(Key::Enter).await?)
            }
            [from] => {
                let key = if target > *from { Key::Down } else { Key::Up };
                let mut seen = snapshot.revision;
                for _ in 0..from.abs_diff(target) {
                    self.session.send_key(key).await?;
                    seen = self.session.changed(seen, KEY_WAIT).await.revision;
                }
                let deadline = Instant::now() + MOVE_WAIT;
                loop {
                    let now = self.session.snapshot();
                    if now.ended.is_some() {
                        return Err(MirrorError::NotRunning);
                    }
                    let on: Vec<u32> = menu(&now)
                        .iter()
                        .filter(|o| o.selected)
                        .map(|o| o.number)
                        .collect();
                    if on == [number] {
                        return Ok(self.session.send_key(Key::Enter).await?);
                    }
                    if Instant::now() >= deadline {
                        return Err(MirrorError::NotMoved);
                    }
                    self.session.changed(now.revision, KEY_WAIT).await;
                }
            }
            // Several marked: which one the keys would move is not known.
            _ => Err(MirrorError::NotMoved),
        }
    }

    pub async fn key(&self, key: MirrorKey) -> Result<(), MirrorError> {
        let key = match key {
            MirrorKey::Enter => Key::Enter,
            MirrorKey::Up => Key::Up,
            MirrorKey::Down => Key::Down,
            MirrorKey::Escape => Key::Escape,
        };
        Ok(self.session.send_key(key).await?)
    }

    /// Sends what the user typed, pressed or pasted on the terminal.
    pub async fn input(&self, input: MirrorInput) -> Result<(), MirrorError> {
        match input {
            MirrorInput::Key(key) => self.session.send_key(key).await?,
            MirrorInput::Text(text) => self.session.send_text(&text).await?,
            MirrorInput::Paste(text) => self.session.send_paste(&text).await?,
        }
        Ok(())
    }

    /// Gives the terminal the size the step shows it at, inside the
    /// block's bounds; the program draws again.
    pub fn resize(&self, cols: u16, rows: u16) -> Result<(), MirrorError> {
        let cols = cols.clamp(MIN_COLS, MAX_COLS as u16);
        let rows = rows.clamp(MIN_ROWS, MAX_ROWS as u16);
        Ok(self.session.resize(cols, rows)?)
    }

    /// Types `text` (the code the vendor's page gave the user) and presses
    /// Enter: one line, trimmed, no control character. Never logged nor
    /// kept.
    pub async fn text(&self, text: &str) -> Result<(), MirrorError> {
        let text = text.trim();
        if text.is_empty()
            || text.chars().count() > MAX_TEXT_CHARS
            || text.chars().any(char::is_control)
        {
            return Err(MirrorError::InvalidText);
        }
        self.session.send_text(text).await?;
        Ok(self.session.send_key(Key::Enter).await?)
    }

    /// Kills the program and what it started.
    pub fn stop(&self) {
        self.session.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::screen::{Color, Cursor, Style};

    const HOSTS: &[&str] = &["login.example.org"];

    fn option(number: u32, label: &str, selected: bool, row: u16) -> MenuOption {
        MenuOption {
            number,
            label: label.into(),
            selected,
            row,
        }
    }

    fn snapshot(lines: Vec<String>) -> PtySnapshot {
        PtySnapshot {
            lines,
            styles: Vec::new(),
            cursor: Cursor::default(),
            cursor_visible: false,
            options: Vec::new(),
            urls: Vec::new(),
            revision: 7,
            ended: None,
        }
    }

    #[test]
    fn a_screen_larger_than_the_block_is_cropped() {
        let mut s = snapshot(vec!["\u{e9}".repeat(300); 60]);
        s.cursor = Cursor { row: 45, col: 3 };
        s.cursor_visible = true;
        s.options = vec![
            option(1, &"l".repeat(500), true, 2),
            option(2, "below the block", false, 41),
        ];
        let v = read(&s, HOSTS);
        assert_eq!(v.lines.len(), MAX_ROWS);
        assert!(v.lines.iter().all(|l| l.chars().count() == MAX_COLS));
        assert_eq!(v.cursor, None, "a cursor outside the block is not shown");
        assert_eq!(v.options.len(), 1);
        assert_eq!(v.options[0].label.chars().count(), MAX_LABEL_CHARS);
        assert_eq!(v.revision, 7);
        assert!(v.running && !v.succeeded && v.readable());

        s.cursor = Cursor { row: 39, col: 159 };
        assert_eq!(read(&s, HOSTS).cursor, Some((39, 159)));
        s.cursor_visible = false;
        assert_eq!(read(&s, HOSTS).cursor, None);

        // Blank rows at the bottom are removed; a blank screen reads as
        // nothing.
        let v = read(
            &snapshot(vec!["a".into(), "  ".into(), String::new()]),
            HOSTS,
        );
        assert_eq!(v.lines, ["a"]);
        assert!(!read(&snapshot(vec![" ".into()]), HOSTS).readable());
    }

    #[test]
    fn a_link_is_found_where_it_is_written_across_rows() {
        let lines: Vec<String> = [
            "See https://example.org/help",
            "  Open https://login.example.org/oauth?sta",
            "  te=abc&x=1 now",
        ]
        .iter()
        .map(|l| l.to_string())
        .collect();
        assert_eq!(
            link_cells(&lines, "https://login.example.org/oauth?state=abc&x=1"),
            [(1, 7, 35), (2, 2, 10)]
        );
        assert_eq!(link_cells(&lines, "https://example.org/help"), [(0, 4, 24)]);
        assert!(link_cells(&lines, "https://example.org/other").is_empty());
    }

    #[test]
    fn the_runs_are_cropped_with_their_rows() {
        let red = Style {
            fg: Color::Ansi(1),
            ..Style::default()
        };
        let run = |len: u16, style: Style| StyleRun { len, style };
        let mut s = snapshot(vec!["x".repeat(300), "ab".into(), "c".into(), " ".into()]);
        s.styles = vec![
            vec![run(100, red), run(100, Style::default()), run(100, red)],
            // Longer than its row (a host could send anything).
            vec![run(1, red), run(9, Style::default())],
            // Fewer style rows than rows: the others are plain.
        ];
        let v = read(&s, HOSTS);
        // The blank row at the bottom went, with its runs.
        assert_eq!(v.lines.len(), 3);
        assert_eq!(v.styles.len(), 3);
        assert_eq!(
            v.styles[0],
            [run(100, red), run(60, Style::default())],
            "cut at the block's width"
        );
        assert_eq!(v.styles[1], [run(1, red), run(1, Style::default())]);
        assert!(v.styles[2].is_empty());
    }

    #[test]
    fn each_number_is_offered_once_and_no_more_than_the_bound() {
        let mut s = snapshot(vec!["x".into()]);
        s.options = vec![
            option(1, "One", false, 0),
            option(2, "Two", true, 1),
            option(1, "One again", false, 2),
            option(3, " ", false, 3),
        ];
        let v = read(&s, HOSTS);
        let shown: Vec<_> = v.options.iter().map(|o| (o.number, &*o.label)).collect();
        assert_eq!(shown, [(1, "One"), (2, "Two")]);
        assert!(v.options[1].selected);

        s.options = (1..=40).map(|n| option(n, "x", false, 0)).collect();
        assert_eq!(read(&s, HOSTS).options.len(), MAX_OPTIONS);
    }

    #[test]
    fn only_a_link_on_the_vendors_hosts_is_offered() {
        let mut s = snapshot(vec!["x".into()]);
        s.urls = vec![
            "https://evil.example/login".into(),
            "http://login.example.org/a".into(),
            "https://login.example.org.evil.example/a".into(),
        ];
        let v = read(&s, HOSTS);
        assert_eq!(v.link, None);
        assert!(v.refused_link);

        s.urls
            .push("https://login.example.org/oauth?state=abc".into());
        let v = read(&s, HOSTS);
        assert_eq!(
            v.link.as_deref(),
            Some("https://login.example.org/oauth?state=abc")
        );
        assert!(!v.refused_link);

        s.urls.clear();
        let v = read(&s, HOSTS);
        assert!(v.link.is_none() && !v.refused_link);
    }

    #[test]
    fn the_end_says_whether_the_program_succeeded() {
        let mut s = snapshot(vec!["done".into()]);
        s.ended = Some(PtyEnd::Exited(Some(0)));
        let v = read(&s, HOSTS);
        assert!(!v.running && v.succeeded);
        for end in [PtyEnd::Exited(Some(1)), PtyEnd::Stopped, PtyEnd::TimedOut] {
            s.ended = Some(end);
            let v = read(&s, HOSTS);
            assert!(!v.running && !v.succeeded);
        }
    }

    #[test]
    fn debug_prints_no_screen_text() {
        let mut s = snapshot(vec!["secret row".into()]);
        s.options = vec![option(1, "secret label", true, 0)];
        s.urls = vec!["https://login.example.org/a?state=secret".into()];
        let v = read(&s, HOSTS);
        let text = format!("{v:?} {:?}", v.options[0]);
        assert!(!text.contains("secret"), "{text}");
    }
}
