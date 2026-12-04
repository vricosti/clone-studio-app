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

//! `--first-run`: the app as on a machine where it never ran, on a data
//! directory of its own, so the real installation can be tried from scratch
//! (language, brain choice with CLI install, the default models' real
//! downloads, name, voice list, voice prints) without touching the user's
//! data. The real data directory (`app_data_dir`, `com.clonestudio.app`:
//! settings, voices, models, the owner's print...) is then never read nor
//! written: every path of the app derives from the one root chosen here
//! ([`root`]), which `lib.rs` hands to the state, the engine, the stage, the
//! local API, the assistant and the CLI brains, and `page.rs` reads.
//!
//! - `--first-run` (or `CLONE_STUDIO_FIRST_RUN=1`): the dedicated directory
//!   `<app data dir>.first-run`, next to the real one, **emptied at each
//!   launch** (it is the app's own scratch directory; see [`wipe`] for the
//!   guards).
//! - `--first-run=keep` (or `CLONE_STUDIO_FIRST_RUN=keep`): the same
//!   directory, kept: what the previous simulated installation downloaded
//!   and made stays (models, environments, voices, setting values), and
//!   the first run is shown again from its wizard (`Root::replay`).
//! - `--first-run=<absolute dir>` (or `CLONE_STUDIO_DATA_DIR=<dir>`): that
//!   directory, created if needed, never emptied; refused when it is the
//!   real data directory, inside it, or one of its parents.
//!
//! The argument wins over the variables. Downloads are real in this mode
//! (that is what it tests); the development shortcuts (`CLONE_STUDIO_*_DIR`)
//! still link local files instead when set. A new data directory gets free
//! loopback ports for the stage and the local API, so a normal instance
//! running at the same time keeps its own.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// What the launch asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    /// The real data directory.
    Off,
    /// The dedicated directory, emptied first; reuses already-downloaded
    /// models from the real data directory (read-only, SHA-256 verified)
    /// unless the user asks to re-download.
    Fresh,
    /// The dedicated directory, emptied first, forcing fresh network downloads
    /// (`--first-run=download` / `CLONE_STUDIO_FIRST_RUN=download`).
    FreshDownload,
    /// The dedicated directory, as the last run left it.
    Keep,
    /// A directory the user named: used, never emptied.
    Dir(PathBuf),
}

impl Mode {
    /// From the arguments (the program name first) and the variables
    /// `CLONE_STUDIO_FIRST_RUN` and `CLONE_STUDIO_DATA_DIR`.
    pub fn parse(
        args: impl IntoIterator<Item = String>,
        first_run_var: Option<String>,
        data_dir_var: Option<String>,
    ) -> Self {
        for a in args.into_iter().skip(1) {
            if a == "--first-run" {
                return Self::Fresh;
            }
            if let Some(v) = a.strip_prefix("--first-run=") {
                return Self::of_value(v);
            }
        }
        if let Some(v) = first_run_var.filter(|v| !v.trim().is_empty()) {
            return match v.trim() {
                "0" | "false" | "no" | "off" => Self::Off,
                "1" | "true" | "yes" | "on" => Self::Fresh,
                other => Self::of_value(other),
            };
        }
        match data_dir_var.filter(|v| !v.trim().is_empty()) {
            Some(d) => Self::Dir(PathBuf::from(d.trim())),
            None => Self::Off,
        }
    }

    fn of_value(v: &str) -> Self {
        match v.trim() {
            "" | "1" | "true" | "fresh" => Self::Fresh,
            "download" | "redownload" => Self::FreshDownload,
            "keep" => Self::Keep,
            dir => Self::Dir(PathBuf::from(dir)),
        }
    }
}

/// The data root chosen for this run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Root {
    pub dir: PathBuf,
    /// Not the real data directory: a simulated first launch.
    pub first_run: bool,
    /// The dedicated directory was emptied at this launch.
    pub wiped: bool,
    /// Read-only `models/` directory of the real installation, used in
    /// first-run mode to avoid re-downloading already-present pinned files
    /// unless the user asks to re-download (`Mode::FreshDownload` or the
    /// Setup screen's checkbox). `None` in normal mode or `FreshDownload`.
    pub seed_models_dir: Option<PathBuf>,
    /// The kept installation shows its first run again: the first-run flags
    /// are cleared at launch, as the app's own replay does, so the wizard
    /// comes first with "already installed" for what is there.
    pub replay: bool,
}

/// `<real>.first-run`, next to the real data directory.
pub fn dedicated(real: &Path) -> PathBuf {
    let mut name = real.file_name().unwrap_or_default().to_os_string();
    name.push(".first-run");
    real.with_file_name(name)
}

/// One path holds the other (or they are the same).
fn overlaps(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

/// The data root for `mode`, created; the dedicated directory emptied for
/// [`Mode::Fresh`]. Never creates, reads or writes anything under `real`
/// unless `mode` is [`Mode::Off`].
pub fn resolve(real: &Path, mode: &Mode) -> io::Result<Root> {
    let (dir, wiped, reuse_models) = match mode {
        Mode::Off => {
            std::fs::create_dir_all(real)?;
            return Ok(Root {
                dir: real.to_path_buf(),
                first_run: false,
                wiped: false,
                seed_models_dir: None,
                replay: false,
            });
        }
        Mode::Fresh => {
            let d = dedicated(real);
            let wiped = wipe(&d, real)?;
            (d, wiped, true)
        }
        Mode::FreshDownload => {
            let d = dedicated(real);
            let wiped = wipe(&d, real)?;
            (d, wiped, false)
        }
        Mode::Keep => (dedicated(real), false, true),
        Mode::Dir(d) => {
            if !d.is_absolute() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("the first-run directory must be absolute: {}", d.display()),
                ));
            }
            // Its real location (links followed, as far as it exists).
            let canon = canonical_prefix(d);
            let real_canon = canonical_prefix(real);
            if overlaps(d, real) || overlaps(&canon, &real_canon) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "the first-run directory {} must not be the app's data directory {}, inside it nor one of its parents",
                        d.display(),
                        real.display()
                    ),
                ));
            }
            (d.clone(), false, true)
        }
    };
    std::fs::create_dir_all(&dir)?;
    prepare(&dir)?;
    Ok(Root {
        dir,
        first_run: true,
        wiped,
        seed_models_dir: reuse_models.then(|| real.join("models")),
        replay: *mode == Mode::Keep,
    })
}

/// `path` with its longest existing prefix resolved (links followed).
fn canonical_prefix(path: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut p = path.to_path_buf();
    loop {
        if let Ok(c) = std::fs::canonicalize(&p) {
            let mut out = c;
            for r in rest.iter().rev() {
                out.push(r);
            }
            return out;
        }
        match (p.file_name().map(|f| f.to_os_string()), p.parent()) {
            (Some(f), Some(parent)) => {
                rest.push(f);
                p = parent.to_path_buf();
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// Empties the dedicated first-run directory. Guarded so that nothing else
/// can ever be deleted: `dir` must be exactly [`dedicated`]`(real)` (so never
/// the real directory, a parent of it, nor a path the user typed), end in
/// `.first-run`, sit next to the real one, and be a plain directory, not a
/// link. Returns whether something was removed.
pub fn wipe(dir: &Path, real: &Path) -> io::Result<bool> {
    let refuse = |why: &str| {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("refusing to empty {}: {why}", dir.display()),
        ))
    };
    if dir != dedicated(real) {
        return refuse("not the dedicated first-run directory");
    }
    if !dir
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.ends_with(".first-run") && n.len() > ".first-run".len())
    {
        return refuse("not named <app data dir>.first-run");
    }
    if overlaps(dir, real) || dir.parent() != real.parent() {
        return refuse("it overlaps the app's data directory");
    }
    if overlaps(&canonical_prefix(dir), &canonical_prefix(real)) {
        return refuse("it resolves into the app's data directory");
    }
    let meta = match std::fs::symlink_metadata(dir) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return refuse("not a plain directory");
    }
    std::fs::remove_dir_all(dir)?;
    Ok(true)
}

/// A new first-run data directory gets free loopback ports for the stage
/// and the local API (written once in its settings file), so that it never
/// takes the ports of a normal instance running beside it. Everything else
/// is a new installation's default.
fn prepare(dir: &Path) -> io::Result<()> {
    let path = dir.join(crate::settings::FILE_NAME);
    if path.try_exists()? {
        return Ok(());
    }
    let free = || -> io::Result<u16> {
        Ok(std::net::TcpListener::bind(("127.0.0.1", 0))?
            .local_addr()?
            .port())
    };
    let s = crate::settings::Settings {
        stage_port: free()?,
        local_api_port: free()?,
        ..Default::default()
    };
    crate::settings::save(&path, &s)
}

static ROOT: OnceLock<Root> = OnceLock::new();

/// Chooses the root once, at launch, from this run's arguments and
/// variables.
pub fn init(real: &Path) -> io::Result<&'static Root> {
    if let Some(r) = ROOT.get() {
        return Ok(r);
    }
    let mode = Mode::parse(
        std::env::args(),
        std::env::var("CLONE_STUDIO_FIRST_RUN").ok(),
        std::env::var("CLONE_STUDIO_DATA_DIR").ok(),
    );
    let root = resolve(real, &mode)?;
    if root.first_run {
        log::warn!(
            "FIRST-RUN MODE: data in {} ({}); the real data directory {} is not used",
            root.dir.display(),
            if root.wiped {
                "emptied at launch"
            } else {
                "kept"
            },
            real.display()
        );
    }
    Ok(ROOT.get_or_init(|| root))
}

/// The data root of this run (the real data directory unless in first-run
/// mode). `None` before [`init`].
pub fn root() -> Option<&'static Root> {
    ROOT.get()
}

/// `LaunchMode` in api.ts.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchMode {
    pub first_run: bool,
    /// The test data's folder, in first-run mode.
    pub data_dir: Option<String>,
    /// True in first-run mode when already-downloaded models exist on this
    /// computer and will be reused by default unless the user opts to
    /// re-download them.
    pub has_local_models: bool,
}

#[tauri::command]
pub fn get_launch_mode() -> LaunchMode {
    match root() {
        Some(r) if r.first_run => LaunchMode {
            first_run: true,
            data_dir: Some(r.dir.to_string_lossy().into_owned()),
            has_local_models: r.seed_models_dir.as_ref().is_some_and(|d| d.is_dir()),
        },
        _ => LaunchMode {
            first_run: false,
            data_dir: None,
            has_local_models: false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        std::iter::once("clone-studio")
            .chain(a.iter().copied())
            .map(String::from)
            .collect()
    }

    #[test]
    fn the_mode_comes_from_the_argument_then_the_variables() {
        assert_eq!(Mode::parse(args(&[]), None, None), Mode::Off);
        assert_eq!(Mode::parse(args(&["--first-run"]), None, None), Mode::Fresh);
        assert_eq!(
            Mode::parse(args(&["--first-run=download"]), None, None),
            Mode::FreshDownload
        );
        assert_eq!(
            Mode::parse(args(&[]), Some("download".into()), None),
            Mode::FreshDownload
        );
        assert_eq!(
            Mode::parse(args(&["--lang", "fr", "--first-run=keep"]), None, None),
            Mode::Keep
        );
        assert_eq!(
            Mode::parse(args(&["--first-run=/tmp/x"]), None, None),
            Mode::Dir("/tmp/x".into())
        );
        assert_eq!(Mode::parse(args(&[]), Some("1".into()), None), Mode::Fresh);
        assert_eq!(
            Mode::parse(args(&[]), Some("keep".into()), None),
            Mode::Keep
        );
        assert_eq!(Mode::parse(args(&[]), Some("0".into()), None), Mode::Off);
        assert_eq!(
            Mode::parse(args(&[]), None, Some("/tmp/d".into())),
            Mode::Dir("/tmp/d".into())
        );
        // The argument wins.
        assert_eq!(
            Mode::parse(args(&["--first-run=keep"]), Some("1".into()), None),
            Mode::Keep
        );
    }

    fn tree(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p.clone());
                    out.push((p, Vec::new()));
                } else {
                    out.push((p.clone(), std::fs::read(&p).unwrap()));
                }
            }
        }
        out.sort();
        out
    }

    /// A real data directory with the user's things in it.
    fn real_with_data(tmp: &Path) -> PathBuf {
        let real = tmp.join("com.clonestudio.app");
        for f in [
            "settings.json",
            "voices/v1/voice.json",
            "models/whisper/ggml.bin",
            "owner/profile.json",
        ] {
            let p = real.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, f).unwrap();
        }
        real
    }

    #[test]
    fn a_fresh_first_run_starts_empty_and_never_touches_the_real_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let real = real_with_data(tmp.path());
        let before = tree(&real);
        let r = resolve(&real, &Mode::Fresh).unwrap();
        assert!(r.first_run && !r.wiped);
        assert_eq!(r.seed_models_dir, Some(real.join("models")));
        assert_eq!(r.dir, tmp.path().join("com.clonestudio.app.first-run"));
        let dl = resolve(&real, &Mode::FreshDownload).unwrap();
        assert!(dl.first_run && dl.seed_models_dir.is_none());
        // A new installation's settings, with ports of its own.
        let s = crate::settings::load(&r.dir.join(crate::settings::FILE_NAME));
        assert_ne!(s.stage_port, crate::settings::DEFAULT_STAGE_PORT);
        assert_eq!(s.init, Default::default());
        assert!(s.assistant_voice_id.is_none() && s.owner_name.is_none());
        // What the app builds on it stays under it.
        let engine = cs_engine::Engine::new(&r.dir, cs_engine::EngineOptions::default());
        engine.start_download_memory(cs_engine::downloads::DEFAULT_MAX_BYTES);
        std::fs::write(r.dir.join("voices-marker"), b"x").unwrap();
        // Kept with `keep` (which alone replays the first run), emptied by
        // the next fresh launch.
        assert!(resolve(&real, &Mode::Keep).unwrap().replay);
        assert!(!resolve(&real, &Mode::Off).unwrap().replay);
        assert!(
            resolve(&real, &Mode::Keep)
                .unwrap()
                .dir
                .join("voices-marker")
                .exists()
        );
        let again = resolve(&real, &Mode::Fresh).unwrap();
        assert!(again.wiped);
        assert!(!again.dir.join("voices-marker").exists());
        assert_eq!(tree(&real), before, "the real data directory is untouched");
        // Nothing else appeared beside them.
        let mut names: Vec<_> = std::fs::read_dir(tmp.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            ["com.clonestudio.app", "com.clonestudio.app.first-run"]
        );
    }

    #[test]
    fn nothing_but_the_dedicated_directory_is_ever_emptied() {
        let tmp = tempfile::tempdir().unwrap();
        let real = real_with_data(tmp.path());
        let before = tree(&real);
        // The real directory, its parent, a user's folder: refused.
        assert!(wipe(&real, &real).is_err());
        assert!(wipe(tmp.path(), &real).is_err());
        let other = tmp.path().join("mine.first-run");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("keep"), b"x").unwrap();
        assert!(wipe(&other, &real).is_err());
        assert!(other.join("keep").exists());
        // A link in place of the dedicated directory is not followed.
        #[cfg(unix)]
        {
            let d = dedicated(&real);
            std::os::unix::fs::symlink(&real, &d).unwrap();
            assert!(wipe(&d, &real).is_err());
            assert!(resolve(&real, &Mode::Fresh).is_err());
            std::fs::remove_file(&d).unwrap();
        }
        // Windows: a junction (what `mklink /J` makes, no rights needed) is
        // a link too.
        #[cfg(windows)]
        {
            let d = dedicated(&real);
            let ok = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&d)
                .arg(&real)
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "the junction could not be made");
            assert!(wipe(&d, &real).is_err());
            assert!(resolve(&real, &Mode::Fresh).is_err());
            // Removing a junction removes the link, not its target.
            std::fs::remove_dir(&d).unwrap();
        }
        assert_eq!(tree(&real), before);
    }

    #[test]
    fn a_named_directory_is_used_never_emptied_and_never_the_real_one() {
        let tmp = tempfile::tempdir().unwrap();
        let real = real_with_data(tmp.path());
        let mine = tmp.path().join("test-data");
        std::fs::create_dir_all(&mine).unwrap();
        std::fs::write(mine.join("keep"), b"x").unwrap();
        let r = resolve(&real, &Mode::Dir(mine.clone())).unwrap();
        assert_eq!(r.dir, mine);
        assert!(r.first_run && !r.wiped && mine.join("keep").exists());
        for bad in [
            real.clone(),
            real.join("voices"),
            tmp.path().to_path_buf(),
            PathBuf::from("relative/dir"),
        ] {
            assert!(resolve(&real, &Mode::Dir(bad.clone())).is_err(), "{bad:?}");
        }
    }
}
