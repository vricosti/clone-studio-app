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

//! Models run by `audiocpp_server`, the HTTP server of audio.cpp
//! (github.com/0xShug0/audio.cpp, Apache-2.0), on 127.0.0.1: one GGUF file
//! per model, which holds the weights, the tokenizer, the codec and the
//! ready-made voices.
//!
//! - the runtime is upstream's own release archive for this platform, pinned
//!   by size and SHA-256 ([`ASSETS`]), downloaded and extracted under
//!   `<root>/runtimes/audiocpp/` ([`AudiocppRuntime`]);
//! - [`server`]: the [`TtsEngine`](crate::tts::TtsEngine) implementation.
//!
//! The entry gives the kind its configuration (`engine_options`): the
//! server's model `family` and `task`.

pub mod server;

pub use server::{AudiocppConfig, AudiocppServer};

use crate::error::{EngineError, Result};
use crate::models::{DownloadProgress, ModelStore};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

/// Environment variable naming a folder that holds a build of audio.cpp
/// laid out as its release archives are (`audiocpp_server`, the libraries
/// and `model_specs/` side by side): the runtime is copied from it instead
/// of downloaded. The way on a platform without a pinned archive.
pub const BUILD_DIR_VAR: &str = "CLONE_STUDIO_AUDIOCPP_BUILD";
/// The backend of that build, given to `--backend` (default: `metal` on
/// macOS, `vulkan` elsewhere).
pub const BUILD_BACKEND_VAR: &str = "CLONE_STUDIO_AUDIOCPP_BACKEND";
/// The version recorded for a runtime copied from a local build.
const LOCAL: &str = "local";
const MANIFEST: &str = ".runtime.json";
/// The folder of per-family model descriptions the server reads beside it.
const SPECS_DIR: &str = "model_specs";

/// One release archive, pinned by size and SHA-256.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asset {
    /// `<os>-<arch>`, as `llm::runtime::current_target` spells it.
    pub target: &'static str,
    pub version: &'static str,
    /// The backend the archive was built with, given to `--backend`.
    pub backend: &'static str,
    pub url: &'static str,
    pub file_name: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

/// The release used, per platform: a row is added once its archive was
/// downloaded, hashed and run.
///
/// Windows x64: the portable Vulkan build (every CPU level as its own
/// `ggml-cpu-*.dll`, the Visual C++ runtime beside it). Hashed on 2026-12-04;
/// `audiocpp_server` ran from its folder on a Radeon RX 5700 XT.
pub const ASSETS: &[Asset] = &[Asset {
    target: "windows-x86_64",
    version: "v0.9.7",
    backend: "vulkan",
    url: "https://github.com/0xShug0/audio.cpp/releases/download/v0.9.7/audio-v0.9.7-bin-windows-x64-vulkan-portable.zip",
    file_name: "audio-v0.9.7-bin-windows-x64-vulkan-portable.zip",
    size: 55_515_226,
    sha256: "8adbafdc9156f6ed5b5e2d15c9e4ece773f5b21a532ff3e28f106b5e5222ae36",
}];

/// The pinned archive for this machine, if there is one.
pub fn current_asset() -> Option<&'static Asset> {
    let t = crate::llm::runtime::current_target();
    ASSETS.iter().find(|a| a.target == t)
}

/// Size of the runtime for display before anything is installed: the
/// archive of this platform (the Windows one elsewhere, until a row exists).
pub fn runtime_bytes_estimate() -> u64 {
    current_asset().or(ASSETS.first()).map_or(0, |a| a.size)
}

pub fn server_bin() -> String {
    format!("audiocpp_server{}", std::env::consts::EXE_SUFFIX)
}

fn runtime_err(reason: String) -> EngineError {
    EngineError::RuntimeInstall {
        model: "audio.cpp",
        reason,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Installed {
    version: String,
    backend: String,
    source: String,
    bytes: u64,
}

/// The installed runtime folder.
#[derive(Debug, Clone)]
pub struct AudiocppRuntime {
    dir: PathBuf,
}

impl AudiocppRuntime {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn server_path(&self) -> PathBuf {
        self.dir.join(server_bin())
    }

    fn installed(&self) -> Option<Installed> {
        serde_json::from_slice(&std::fs::read(self.dir.join(MANIFEST)).ok()?).ok()
    }

    /// The pinned version is installed. Blocking.
    pub fn is_installed(&self) -> bool {
        self.server_path().is_file()
            && self.installed().is_some_and(|i| {
                i.version == LOCAL || current_asset().is_none_or(|a| a.version == i.version)
            })
    }

    pub fn installed_bytes(&self) -> Option<u64> {
        self.installed().map(|i| i.bytes)
    }

    /// The backend of the installed build.
    pub fn backend(&self) -> Option<String> {
        self.installed().map(|i| i.backend)
    }

    /// Downloads this platform's pinned archive with `store` and extracts
    /// it. A failed or cancelled install leaves the previous runtime
    /// untouched.
    pub async fn install(
        &self,
        store: &ModelStore,
        progress: &(dyn Fn(u64, u64, &str) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let parent = self
            .dir
            .parent()
            .ok_or_else(|| EngineError::Internal("runtime folder has no parent".into()))?
            .to_path_buf();
        if let Some(build) = std::env::var_os(BUILD_DIR_VAR).filter(|v| !v.is_empty()) {
            return self
                .install_from_build(PathBuf::from(build), parent, progress)
                .await;
        }
        let asset = current_asset().ok_or_else(|| EngineError::RuntimeNotInBuild {
            model: "audio.cpp",
            detail: format!(
                "No release is pinned for this platform ({}): build audio.cpp and name its \
                 folder in {BUILD_DIR_VAR}",
                crate::llm::runtime::current_target()
            ),
        })?;
        let archive = parent.join(".downloads").join(asset.file_name);
        let cb = |p: DownloadProgress| progress(p.downloaded_bytes, p.total_bytes, asset.file_name);
        store
            .ensure_url(
                asset.url,
                asset.file_name,
                asset.size,
                Some(asset.sha256),
                &archive,
                &cb,
                cancel,
            )
            .await?;
        let staging = parent.join(".audiocpp.staging");
        let (a, s) = (archive.clone(), staging.clone());
        let result = async {
            let bytes = tokio::task::spawn_blocking(move || -> Result<u64> {
                match std::fs::remove_dir_all(&s) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(EngineError::io(&s, e)),
                }
                std::fs::create_dir_all(&s).map_err(|e| EngineError::io(&s, e))?;
                let f = std::fs::File::open(&a).map_err(|e| EngineError::io(&a, e))?;
                extract(f, &s)
            })
            .await
            .map_err(|e| EngineError::Internal(e.to_string()))??;
            if cancel.is_cancelled() {
                return Err(EngineError::Cancelled);
            }
            if !staging.join(server_bin()).is_file() {
                return Err(runtime_err(format!("the release has no {}", server_bin())));
            }
            let data = serde_json::to_vec_pretty(&Installed {
                version: asset.version.into(),
                backend: asset.backend.into(),
                source: asset.url.into(),
                bytes,
            })
            .map_err(|e| EngineError::Internal(e.to_string()))?;
            crate::pyenv::write_atomic(&staging.join(MANIFEST), &data).await?;
            match tokio::fs::remove_dir_all(&self.dir).await {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(EngineError::io(&self.dir, e)),
            }
            tokio::fs::rename(&staging, &self.dir)
                .await
                .map_err(|e| EngineError::io(&self.dir, e))
        }
        .await;
        if result.is_err() {
            let _ = tokio::fs::remove_dir_all(&staging).await;
        }
        // The archive is only needed once.
        let _ = tokio::fs::remove_file(&archive).await;
        result
    }
}

impl AudiocppRuntime {
    /// Copies the kept files of a local build folder (see [`BUILD_DIR_VAR`]).
    async fn install_from_build(
        &self,
        build: PathBuf,
        parent: PathBuf,
        progress: &(dyn Fn(u64, u64, &str) + Send + Sync),
    ) -> Result<()> {
        let staging = parent.join(".audiocpp.staging");
        let (b, s) = (build.clone(), staging.clone());
        let copied = tokio::task::spawn_blocking(move || -> Result<u64> {
            match std::fs::remove_dir_all(&s) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(EngineError::io(&s, e)),
            }
            let mut total = 0u64;
            for sub in ["", SPECS_DIR] {
                let from = b.join(sub);
                let Ok(list) = std::fs::read_dir(&from) else {
                    continue;
                };
                for e in list.flatten() {
                    let name = e.file_name().to_string_lossy().into_owned();
                    let rel = if sub.is_empty() {
                        name
                    } else {
                        format!("{sub}/{name}")
                    };
                    let (Some(rel), true) = (kept(&rel), e.path().is_file()) else {
                        continue;
                    };
                    let dest = s.join(&rel);
                    if let Some(p) = dest.parent() {
                        std::fs::create_dir_all(p).map_err(|e| EngineError::io(p, e))?;
                    }
                    total +=
                        std::fs::copy(e.path(), &dest).map_err(|e| EngineError::io(&dest, e))?;
                }
            }
            Ok(total)
        })
        .await
        .map_err(|e| EngineError::Internal(e.to_string()))?;
        let result = async {
            let bytes = copied?;
            if !staging.join(server_bin()).is_file() {
                return Err(runtime_err(format!(
                    "{BUILD_DIR_VAR} ({}) holds no {}",
                    build.display(),
                    server_bin()
                )));
            }
            progress(bytes, bytes, "");
            let backend = std::env::var(BUILD_BACKEND_VAR)
                .ok()
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| {
                    if cfg!(target_os = "macos") {
                        "metal"
                    } else {
                        "vulkan"
                    }
                    .into()
                });
            let data = serde_json::to_vec_pretty(&Installed {
                version: LOCAL.into(),
                backend,
                source: build.display().to_string(),
                bytes,
            })
            .map_err(|e| EngineError::Internal(e.to_string()))?;
            crate::pyenv::write_atomic(&staging.join(MANIFEST), &data).await?;
            match tokio::fs::remove_dir_all(&self.dir).await {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(EngineError::io(&self.dir, e)),
            }
            tokio::fs::rename(&staging, &self.dir)
                .await
                .map_err(|e| EngineError::io(&self.dir, e))
        }
        .await;
        if result.is_err() {
            let _ = tokio::fs::remove_dir_all(&staging).await;
        }
        result
    }
}

/// Where an archive entry goes, if it is kept: the server, the libraries
/// and the licence at the root, the model descriptions one folder down.
/// The other tools, the scripts and everything else are skipped unread.
fn kept(name: &str) -> Option<PathBuf> {
    let plain = |s: &str| {
        !s.is_empty() && s != "." && s != ".." && !s.contains(['/', '\\', ':']) && !s.contains('\0')
    };
    match name.split_once('/') {
        None if plain(name) => {
            let lib = name.ends_with(".dll")
                || name.ends_with(".dylib")
                || name.ends_with(".so")
                || name.contains(".so.");
            (name == server_bin() || name == "LICENSE" || lib).then(|| PathBuf::from(name))
        }
        Some((SPECS_DIR, file)) if plain(file) && file.ends_with(".json") => {
            Some(Path::new(SPECS_DIR).join(file))
        }
        _ => None,
    }
}

/// Extracts the kept entries into `staging` and returns their total size.
/// Refused (the whole extraction fails): an encrypted entry, a symlink, a
/// kept name met twice. Names are matched whole by [`kept`], so no entry
/// can be written outside `staging`.
fn extract(reader: impl std::io::Read + std::io::Seek, staging: &Path) -> Result<u64> {
    let unreadable = |e: zip::result::ZipError| runtime_err(format!("unreadable archive: {e}"));
    let mut zip = zip::ZipArchive::new(reader).map_err(unreadable)?;
    let mut seen = std::collections::HashSet::new();
    let mut total = 0u64;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(unreadable)?;
        if entry.is_dir() {
            continue;
        }
        let name = String::from_utf8_lossy(entry.name_raw()).into_owned();
        let Some(rel) = kept(&name) else {
            continue;
        };
        if entry.is_symlink() || entry.encrypted() {
            return Err(runtime_err(format!("unsafe archive: {name:?}")));
        }
        if !seen.insert(rel.clone()) {
            return Err(runtime_err(format!("unsafe archive: {name:?} twice")));
        }
        let dest = staging.join(&rel);
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p).map_err(|e| EngineError::io(p, e))?;
        }
        let mut out = std::fs::File::create(&dest).map_err(|e| EngineError::io(&dest, e))?;
        total += std::io::copy(&mut entry, &mut out).map_err(|e| EngineError::io(&dest, e))?;
        #[cfg(unix)]
        if rel.as_os_str() == server_bin().as_str() {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755))
                .map_err(|e| EngineError::io(&dest, e))?;
        }
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn only_the_server_its_libraries_and_the_model_descriptions_are_kept() {
        assert_eq!(kept(&server_bin()), Some(PathBuf::from(server_bin())));
        assert_eq!(
            kept("ggml-vulkan.dll"),
            Some(PathBuf::from("ggml-vulkan.dll"))
        );
        assert_eq!(kept("LICENSE"), Some(PathBuf::from("LICENSE")));
        assert_eq!(
            kept("model_specs/voxtral_tts.json"),
            Some(Path::new("model_specs").join("voxtral_tts.json"))
        );
        for skipped in [
            "audiocpp_cli.exe",
            "tools/model_manager_v2.py",
            "model_specs/../evil.json",
            "model_specs/a/b.json",
            "../ggml.dll",
            "/ggml.dll",
            "c:ggml.dll",
            "model_specs\\x.json",
        ] {
            assert_eq!(kept(skipped), None, "{skipped}");
        }
    }

    #[test]
    fn an_archive_is_extracted_to_the_kept_files_only() {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            let o = zip::write::SimpleFileOptions::default();
            for (name, body) in [
                (server_bin(), "server"),
                ("ggml.dll".to_string(), "lib"),
                ("model_specs/m.json".to_string(), "{}"),
                ("tools/x.py".to_string(), "print()"),
                ("../out.dll".to_string(), "no"),
            ] {
                w.start_file(name, o).unwrap();
                w.write_all(body.as_bytes()).unwrap();
            }
            w.finish().unwrap();
        }
        let dir = tempfile::tempdir().unwrap();
        let staging = dir.path().join("s");
        std::fs::create_dir_all(&staging).unwrap();
        let total = extract(buf, &staging).unwrap();
        assert_eq!(total, 6 + 3 + 2);
        assert!(staging.join(server_bin()).is_file());
        assert!(staging.join("model_specs").join("m.json").is_file());
        assert!(!staging.join("tools").exists());
        assert!(!dir.path().join("out.dll").exists());
    }

    #[test]
    fn every_asset_is_pinned() {
        for a in ASSETS {
            assert!(
                a.url
                    .starts_with("https://github.com/0xShug0/audio.cpp/releases/download/")
            );
            assert!(a.url.ends_with(a.file_name) && a.url.contains(a.version));
            assert_eq!(a.sha256.len(), 64);
            assert!(a.size > 0);
        }
    }
}
