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

//! ZONOS3-Mini's native runtime: `zonos3-server`, `spk-encoder-cli` and the
//! ggml shared libraries they load, kept in `<root>/runtimes/zonos3-mini/`.
//!
//! The binaries name their libraries `@rpath/libggml*.0.dylib` (macOS) with
//! absolute rpaths into the build tree. Rather than rewrite load commands
//! (which also invalidates the ad-hoc signature), the libraries are copied
//! next to the binaries and every spawn puts that folder first on the
//! loader's search path ([`Runtime::library_env`]). `DYLD_LIBRARY_PATH` is
//! searched before rpaths, so the build tree is never used, even when it
//! still exists.
//!
//! A runtime is complete when `.runtime.json` lists files that all exist
//! with their recorded size, like the model manifests.
//!
//! Where it comes from, in this order ([`find_source`]):
//!
//! 1. **The runtime bundled with the app** (compiled per OS and shipped in
//!    the installer). The host passes its read-only folder (Tauri's resource
//!    directory); it holds the files and a `manifest.json` written by
//!    `scripts/build-zonos-runtime.ps1` (names, sizes, SHA-256, upstream
//!    commit, backend, flags). It is *copied* into `runtimes/zonos3-mini/`
//!    rather than run in place, so the rest of the engine (artifacts, the
//!    setup status, the library path, macOS's copy of a signed binary) is
//!    the same whatever the source; every copied file is hashed against the
//!    manifest. When the app is updated and its bundle differs from what
//!    was copied, [`Runtime::refresh_from_bundle`] copies it again before
//!    the next server start.
//! 2. **A local development build** (`CLONE_STUDIO_ZONOS3_BUILD`, see
//!    [`dev_build_dir`]): `tauri dev` has no bundle. A folder produced by
//!    the build script (it has a `manifest.json`) is treated as a bundle,
//!    hashes checked; a raw CMake build tree is copied by size only.
//! 3. Otherwise the clear error of [`dev_build_dir`].

use crate::error::{EngineError, Result};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

pub const SERVER_BIN: &str = "zonos3-server";
pub const ENCODER_BIN: &str = "spk-encoder-cli";
/// Size of the runtime, for display before anything is installed: the
/// macOS arm64 build (two binaries and five ggml libraries) is 23.5 MB, the
/// Windows x64 build the app ships (2026-11-26: two binaries, the Vulkan
/// backend, one CPU backend per x86-64 level, the app-local C++ runtime,
/// licences and manifest) 69.3 MB, 40 MB of it `ggml-vulkan.dll`.
pub const RUNTIME_BYTES_ESTIMATE: u64 = if cfg!(windows) {
    69_300_000
} else {
    23_500_000
};
/// Environment variable naming a local `servers/ggml/build` directory.
pub const BUILD_DIR_VAR: &str = "CLONE_STUDIO_ZONOS3_BUILD";
/// The manifest of a bundled runtime (written by the build script).
pub const BUNDLE_MANIFEST: &str = "manifest.json";
const MANIFEST: &str = ".runtime.json";

/// What tells one native runtime from another: this module installs any
/// set of binaries built by us with the ggml libraries they load, so a
/// second server kind reuses it with its own names.
#[derive(Debug, PartialEq, Eq)]
pub struct RuntimeSpec {
    /// The model's product name, for error messages.
    pub model: &'static str,
    /// The folder under `<root>/runtimes/`.
    pub dir: &'static str,
    /// The binaries a complete runtime holds, the server first.
    pub bins: &'static [&'static str],
    /// Environment variable naming a local build directory (development).
    pub build_var: &'static str,
    /// How to build it, said when there is neither bundle nor build.
    pub build_hint: &'static str,
}

/// ZONOS3-Mini's runtime.
pub const ZONOS: RuntimeSpec = RuntimeSpec {
    model: "ZONOS3-Mini",
    dir: "zonos3-mini",
    bins: &[SERVER_BIN, ENCODER_BIN],
    build_var: BUILD_DIR_VAR,
    build_hint: "scripts/build-zonos-runtime.ps1 on Windows, or servers/ggml of the ZONOS3-Mini repository",
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Manifest {
    /// Where the files were copied from (diagnostics only).
    source: String,
    /// The upstream commit, for a runtime copied from a bundle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    commit: Option<String>,
    /// `cpu`, `vulkan`, `metal`..., for a runtime copied from a bundle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    backend: Option<String>,
    files: Vec<ManifestFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ManifestFile {
    name: String,
    size: u64,
    /// Checked at copy time; absent for a raw development build.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sha256: Option<String>,
}

/// `manifest.json` of a bundled runtime. Only what the engine needs is
/// read; the script records more (build flags, toolchain) for people.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct BundleManifest {
    pub upstream: BundleUpstream,
    /// The ggml backend compiled in besides the CPU: `cpu` (none),
    /// `vulkan`, `metal`.
    pub backend: String,
    pub files: Vec<BundleFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct BundleUpstream {
    pub repo: String,
    pub commit: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct BundleFile {
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

impl BundleManifest {
    /// Reads and checks `<dir>/manifest.json`: both binaries listed, plain
    /// file names only (a manifest must not make the copy write outside the
    /// runtime folder), lower-case 64-digit hashes. Blocking.
    pub fn read(dir: &Path) -> Result<Self> {
        Self::read_for(&ZONOS, dir)
    }

    /// [`read`](Self::read) for the runtime `spec` describes.
    pub fn read_for(spec: &'static RuntimeSpec, dir: &Path) -> Result<Self> {
        let path = dir.join(BUNDLE_MANIFEST);
        let bad = |reason: String| EngineError::RuntimeInstall {
            model: spec.model,
            reason: format!("the bundled runtime's {}: {reason}", path.display()),
        };
        let data = std::fs::read(&path).map_err(|e| EngineError::io(&path, e))?;
        let m: Self = serde_json::from_slice(&data).map_err(|e| bad(e.to_string()))?;
        for b in spec.bins {
            if !m.files.iter().any(|f| f.name == exe(b)) {
                return Err(bad(format!("{} is not listed", exe(b))));
            }
        }
        for f in &m.files {
            let plain = !f.name.is_empty()
                && f.name != "."
                && f.name != ".."
                && !f.name.contains(['/', '\\', ':'])
                && f.name != MANIFEST;
            if !plain {
                return Err(bad(format!("{:?} is not a plain file name", f.name)));
            }
            if f.sha256.len() != 64
                || !f
                    .sha256
                    .bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
            {
                return Err(bad(format!("{} has no valid SHA-256", f.name)));
            }
        }
        Ok(m)
    }

    fn same_files(&self, installed: &Manifest) -> bool {
        self.files.len() == installed.files.len()
            && self.files.iter().all(|b| {
                installed.files.iter().any(|i| {
                    i.name == b.name && i.size == b.size && i.sha256.as_deref() == Some(&b.sha256)
                })
            })
    }
}

/// Where [`Runtime::install`] copies from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeSource {
    /// A folder with a `manifest.json`: the app's bundle, or the build
    /// script's output named by `CLONE_STUDIO_ZONOS3_BUILD`.
    Bundle(PathBuf),
    /// A raw CMake build tree (development).
    DevBuild(PathBuf),
}

/// The source to install from: the bundle when the host has one, else the
/// development build directory (an override, else `CLONE_STUDIO_ZONOS3_BUILD`),
/// else the error of [`dev_build_dir`]. Blocking.
/// Where the runtime is installed under the app data directory.
pub fn install_dir(root: &Path) -> PathBuf {
    install_dir_for(&ZONOS, root)
}

/// Where the runtime `spec` describes is installed.
pub fn install_dir_for(spec: &RuntimeSpec, root: &Path) -> PathBuf {
    root.join("runtimes").join(spec.dir)
}

pub fn find_source(bundle: Option<&Path>, build_override: Option<&Path>) -> Result<RuntimeSource> {
    find_source_for(&ZONOS, bundle, build_override)
}

/// [`find_source`] for the runtime `spec` describes.
pub fn find_source_for(
    spec: &'static RuntimeSpec,
    bundle: Option<&Path>,
    build_override: Option<&Path>,
) -> Result<RuntimeSource> {
    if let Some(b) = bundle.filter(|b| b.join(BUNDLE_MANIFEST).is_file()) {
        return Ok(RuntimeSource::Bundle(b.to_path_buf()));
    }
    let dir = dev_build_dir_for(spec, build_override)?;
    Ok(if dir.join(BUNDLE_MANIFEST).is_file() {
        RuntimeSource::Bundle(dir)
    } else {
        RuntimeSource::DevBuild(dir)
    })
}

/// One file to install: its source and its name in the runtime folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeFile {
    pub source: PathBuf,
    pub name: String,
    pub size: u64,
    /// Expected hash of the copy (bundles); `None` copies by size only.
    pub sha256: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Runtime {
    spec: &'static RuntimeSpec,
    dir: PathBuf,
    /// The host's bundled runtime folder, if it has one.
    bundle: Option<PathBuf>,
}

impl Runtime {
    /// `dir` is `<root>/runtimes/zonos3-mini`.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            spec: &ZONOS,
            dir: dir.into(),
            bundle: None,
        }
    }

    /// The same, installed from the app's bundled runtime folder `bundle`
    /// when it holds one (see the module doc).
    pub fn with_bundle(dir: impl Into<PathBuf>, bundle: Option<PathBuf>) -> Self {
        Self {
            spec: &ZONOS,
            dir: dir.into(),
            bundle,
        }
    }

    /// The runtime `spec` describes, under `root`, installed from the
    /// app's bundled folder `bundle` when it holds one.
    pub fn for_spec(spec: &'static RuntimeSpec, root: &Path, bundle: Option<PathBuf>) -> Self {
        Self {
            spec,
            dir: install_dir_for(spec, root),
            bundle,
        }
    }

    pub fn spec(&self) -> &'static RuntimeSpec {
        self.spec
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn bundle(&self) -> Option<&Path> {
        self.bundle.as_deref()
    }

    /// The backend the installed runtime was built with (`cpu`, `vulkan`,
    /// `metal`), when it came from a bundle. Blocking.
    pub fn backend(&self) -> Option<String> {
        read_manifest(&self.dir).and_then(|m| m.backend)
    }

    /// True when a bundle is configured and readable and the installed
    /// copy is missing or is not exactly its files (an app update brought
    /// another runtime, or the copy came from a development build). Cheap:
    /// two small JSON files and the sizes. Blocking.
    pub fn bundle_differs(&self) -> bool {
        let Some(b) = self.bundle.as_deref() else {
            return false;
        };
        if !b.join(BUNDLE_MANIFEST).is_file() {
            return false;
        }
        let Ok(bm) = BundleManifest::read_for(self.spec, b) else {
            return false;
        };
        !(self.is_installed() && read_manifest(&self.dir).is_some_and(|m| bm.same_files(&m)))
    }

    /// Copies the bundle again when [`bundle_differs`](Self::bundle_differs).
    /// Returns whether it copied. Run before a server start: a server
    /// still running from the old copy would hold its files open (Windows).
    pub async fn refresh_from_bundle(&self, cancel: &CancellationToken) -> Result<bool> {
        let me = self.clone();
        let differs = tokio::task::spawn_blocking(move || me.bundle_differs())
            .await
            .map_err(|e| EngineError::Internal(e.to_string()))?;
        let Some(b) = self.bundle.clone().filter(|_| differs) else {
            return Ok(false);
        };
        self.install(&RuntimeSource::Bundle(b), &|_, _, _| {}, cancel)
            .await?;
        Ok(true)
    }

    /// Installs from `source` (see [`find_source`]).
    pub async fn install(
        &self,
        source: &RuntimeSource,
        progress: &(dyn Fn(u64, u64, &str) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        match source {
            RuntimeSource::Bundle(b) => self.install_from_bundle(b, progress, cancel).await,
            RuntimeSource::DevBuild(b) => self.install_from_build(b, progress, cancel).await,
        }
    }

    /// Copies a bundled runtime, every file hashed against its manifest.
    pub async fn install_from_bundle(
        &self,
        bundle: &Path,
        progress: &(dyn Fn(u64, u64, &str) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let (b, spec) = (bundle.to_path_buf(), self.spec);
        let (manifest, files) = tokio::task::spawn_blocking(move || plan_bundle_for(spec, &b))
            .await
            .map_err(|e| EngineError::Internal(e.to_string()))??;
        self.install_files(
            files,
            bundle,
            Some(manifest.upstream.commit),
            Some(manifest.backend),
            progress,
            cancel,
        )
        .await
    }

    pub fn server_path(&self) -> PathBuf {
        self.dir.join(exe(self.spec.bins[0]))
    }

    /// ZONOS3-Mini's speaker encoder.
    pub fn encoder_path(&self) -> PathBuf {
        self.dir.join(exe(ENCODER_BIN))
    }

    /// Cheap and offline: the manifest lists the binaries and every listed
    /// file has its size. Blocking.
    pub fn is_installed(&self) -> bool {
        let Some(m) = read_manifest(&self.dir) else {
            return false;
        };
        self.spec
            .bins
            .iter()
            .all(|b| m.files.iter().any(|f| f.name == exe(b)))
            && m.files.iter().all(|f| {
                std::fs::metadata(self.dir.join(&f.name))
                    .is_ok_and(|md| md.is_file() && md.len() == f.size)
            })
    }

    /// Bytes on disk according to the manifest, if installed.
    pub fn installed_bytes(&self) -> Option<u64> {
        read_manifest(&self.dir).map(|m| m.files.iter().map(|f| f.size).sum())
    }

    /// Environment that makes the binaries load the libraries of this
    /// folder: the platform's library search path, this folder first.
    pub fn library_env(&self) -> Vec<(OsString, OsString)> {
        let var = if cfg!(target_os = "macos") {
            "DYLD_LIBRARY_PATH"
        } else if cfg!(windows) {
            // Windows looks next to the executable first anyway.
            "PATH"
        } else {
            "LD_LIBRARY_PATH"
        };
        let mut paths = vec![self.dir.clone()];
        if let Some(old) = std::env::var_os(var) {
            paths.extend(std::env::split_paths(&old));
        }
        match std::env::join_paths(paths) {
            Ok(v) => vec![(var.into(), v)],
            Err(_) => vec![(var.into(), self.dir.clone().into())],
        }
    }

    /// Copies the runtime from a local build (see [`dev_build_dir`]) into a
    /// staging folder, then swaps it into place. `progress(done, total,
    /// file)` counts bytes. A cancelled or failed copy leaves the previous
    /// runtime, if any, untouched.
    pub async fn install_from_build(
        &self,
        build: &Path,
        progress: &(dyn Fn(u64, u64, &str) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let (b, spec) = (build.to_path_buf(), self.spec);
        let files = tokio::task::spawn_blocking(move || plan_copy_for(spec, &b))
            .await
            .map_err(|e| EngineError::Internal(e.to_string()))??;
        self.install_files(files, build, None, None, progress, cancel)
            .await
    }

    /// Copies `files` into a staging folder, checks the hashes it has,
    /// writes `.runtime.json`, then swaps the folder into place.
    async fn install_files(
        &self,
        files: Vec<RuntimeFile>,
        source: &Path,
        commit: Option<String>,
        backend: Option<String>,
        progress: &(dyn Fn(u64, u64, &str) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let total: u64 = files.iter().map(|f| f.size).sum();
        let parent = self
            .dir
            .parent()
            .ok_or_else(|| EngineError::Internal("runtime folder has no parent".into()))?
            .to_path_buf();
        let name = self
            .dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let staging = parent.join(format!(".{name}.staging"));
        let _ = tokio::fs::remove_dir_all(&staging).await;
        tokio::fs::create_dir_all(&staging)
            .await
            .map_err(|e| EngineError::io(&staging, e))?;

        let model = self.spec.model;
        let mut done = 0u64;
        progress(done, total, "");
        let result: Result<()> = async {
            for f in &files {
                if cancel.is_cancelled() {
                    return Err(EngineError::Cancelled);
                }
                let (src, dest) = (f.source.clone(), staging.join(&f.name));
                let (name, size, want) = (f.name.clone(), f.size, f.sha256.clone());
                // fs::copy follows symlinks (libggml.0.dylib -> .0.27.0) and
                // keeps the mode and, on macOS, the code signature. The copy
                // is hashed, not the source: that also catches a bad copy.
                tokio::task::spawn_blocking(move || {
                    std::fs::copy(&src, &dest).map_err(|e| EngineError::io(&src, e))?;
                    let len = std::fs::metadata(&dest)
                        .map_err(|e| EngineError::io(&dest, e))?
                        .len();
                    let hash_ok = match &want {
                        None => true,
                        Some(w) => {
                            crate::models::sha256_file(&dest)
                                .map_err(|e| EngineError::io(&dest, e))?
                                == *w
                        }
                    };
                    if len != size || !hash_ok {
                        return Err(EngineError::RuntimeInstall {
                            model,
                            reason: format!(
                                "{name} does not match its expected size or SHA-256 \
                                 after the copy: the bundled runtime or the disk is damaged \
                                 (reinstalling the app restores the bundle)"
                            ),
                        });
                    }
                    Ok(())
                })
                .await
                .map_err(|e| EngineError::Internal(e.to_string()))??;
                done += f.size;
                progress(done, total, &f.name);
            }
            let manifest = Manifest {
                source: source.display().to_string(),
                commit,
                backend,
                files: files
                    .iter()
                    .map(|f| ManifestFile {
                        name: f.name.clone(),
                        size: f.size,
                        sha256: f.sha256.clone(),
                    })
                    .collect(),
            };
            let data = serde_json::to_vec_pretty(&manifest)
                .map_err(|e| EngineError::Internal(e.to_string()))?;
            crate::pyenv::write_atomic(&staging.join(MANIFEST), &data).await?;
            if cancel.is_cancelled() {
                return Err(EngineError::Cancelled);
            }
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

/// The development path, used when the host has no bundled runtime (`tauri
/// dev`, examples, tests): a local `servers/ggml/build` directory of a
/// ZONOS3-Mini checkout, or the output folder of
/// `scripts/build-zonos-runtime.ps1`, given by `override_dir` or else by the
/// `CLONE_STUDIO_ZONOS3_BUILD` environment variable.
pub fn dev_build_dir(override_dir: Option<&Path>) -> Result<PathBuf> {
    dev_build_dir_for(&ZONOS, override_dir)
}

/// [`dev_build_dir`] for the runtime `spec` describes.
pub fn dev_build_dir_for(
    spec: &'static RuntimeSpec,
    override_dir: Option<&Path>,
) -> Result<PathBuf> {
    let var = spec.build_var;
    let dir = match override_dir {
        Some(d) => d.to_path_buf(),
        None => std::env::var_os(var)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| EngineError::RuntimeInstall {
                model: spec.model,
                reason: format!(
                    "this build of the app has no bundled {} runtime. For \
                     development, build it ({}) and set \
                     {var} to its output or build directory",
                    spec.model, spec.build_hint
                ),
            })?,
    };
    if dir.is_dir() {
        Ok(dir)
    } else {
        Err(EngineError::RuntimeInstall {
            model: spec.model,
            reason: format!("{var} is not a directory: {}", dir.display()),
        })
    }
}

/// Where a build directory keeps its binaries: its root (Makefile and Ninja
/// builds, as on macOS), else the folders CMake's multi-config generators
/// (Visual Studio) and ggml's `bin` output use on Windows. The first folder
/// holding the server wins.
fn binary_dir(spec: &RuntimeSpec, build: &Path) -> PathBuf {
    let candidates = [
        build.to_path_buf(),
        build.join("Release"),
        build.join("bin"),
        build.join("bin").join("Release"),
        build.join("RelWithDebInfo"),
        build.join("bin").join("RelWithDebInfo"),
    ];
    candidates
        .iter()
        .find(|d| d.join(exe(spec.bins[0])).is_file())
        .cloned()
        .unwrap_or_else(|| build.to_path_buf())
}

/// What to copy from a build directory: both binaries from its root (see
/// [`binary_dir`]), and the ggml libraries under `ggml/src` or next to the
/// binaries by the names the binaries load them by (`libggml*.0.dylib` on
/// macOS, `libggml*.so.0` on Linux, `ggml*.dll` on Windows, where Windows
/// finds them next to the executable). Blocking.
pub fn plan_copy(build: &Path) -> Result<Vec<RuntimeFile>> {
    plan_copy_for(&ZONOS, build)
}

/// [`plan_copy`] for the runtime `spec` describes.
pub fn plan_copy_for(spec: &'static RuntimeSpec, build: &Path) -> Result<Vec<RuntimeFile>> {
    let bin_dir = binary_dir(spec, build);
    let mut files = Vec::new();
    for b in spec.bins {
        let src = bin_dir.join(exe(b));
        let md = std::fs::metadata(&src).map_err(|_| EngineError::RuntimeInstall {
            model: spec.model,
            reason: format!("{} is missing from {}", exe(b), build.display()),
        })?;
        files.push(RuntimeFile {
            source: src,
            name: exe(b),
            size: md.len(),
            sha256: None,
        });
    }
    let mut libs = Vec::new();
    collect_libs(&build.join("ggml/src"), 2, &mut libs);
    collect_libs(build, 0, &mut libs);
    // ggml's own output folder for shared libraries (`bin/<config>/` with
    // a multi-config generator), when the binaries are built elsewhere.
    collect_libs(&build.join("bin"), 1, &mut libs);
    if bin_dir != build {
        collect_libs(&bin_dir, 0, &mut libs);
    }
    libs.sort_by(|a, b| a.name.cmp(&b.name));
    libs.dedup_by(|a, b| a.name == b.name);
    files.extend(libs);
    Ok(files)
}

fn collect_libs(dir: &Path, depth: usize, out: &mut Vec<RuntimeFile>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let path = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        // `metadata` follows symlinks: the size of what gets copied.
        let Ok(md) = std::fs::metadata(&path) else {
            continue;
        };
        if md.is_dir() {
            if depth > 0 {
                collect_libs(&path, depth - 1, out);
            }
        } else if is_runtime_lib(&name) {
            out.push(RuntimeFile {
                source: path,
                name,
                size: md.len(),
                sha256: None,
            });
        }
    }
}

/// What to copy from a bundle: exactly the files its manifest lists, each
/// present with its size (the hash is checked on the copy). Blocking.
pub fn plan_bundle(bundle: &Path) -> Result<(BundleManifest, Vec<RuntimeFile>)> {
    plan_bundle_for(&ZONOS, bundle)
}

/// [`plan_bundle`] for the runtime `spec` describes.
pub fn plan_bundle_for(
    spec: &'static RuntimeSpec,
    bundle: &Path,
) -> Result<(BundleManifest, Vec<RuntimeFile>)> {
    let m = BundleManifest::read_for(spec, bundle)?;
    let files = m
        .files
        .iter()
        .map(|f| {
            let src = bundle.join(&f.name);
            match std::fs::metadata(&src) {
                Ok(md) if md.is_file() && md.len() == f.size => Ok(RuntimeFile {
                    source: src,
                    name: f.name.clone(),
                    size: f.size,
                    sha256: Some(f.sha256.clone()),
                }),
                _ => Err(EngineError::RuntimeInstall {
                    model: spec.model,
                    reason: format!(
                        "{} is missing from the bundled runtime {} or has the wrong size \
                         (reinstalling the app restores it)",
                        f.name,
                        bundle.display()
                    ),
                }),
            }
        })
        .collect::<Result<Vec<_>>>()?;
    Ok((m, files))
}

/// The soname the binaries load (`libggml-cpu.0.dylib`), not the versioned
/// file it links to (`libggml-cpu.0.27.0.dylib`) nor the dev link
/// (`libggml-cpu.dylib`).
fn is_runtime_lib(name: &str) -> bool {
    let stem = if cfg!(target_os = "macos") {
        name.strip_prefix("lib")
            .and_then(|n| n.strip_suffix(".0.dylib"))
    } else if cfg!(windows) {
        name.strip_suffix(".dll")
    } else {
        name.strip_prefix("lib")
            .and_then(|n| n.strip_suffix(".so.0"))
    };
    stem.is_some_and(|s| s.starts_with("ggml") && !s.contains('.'))
}

fn exe(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

fn read_manifest(dir: &Path) -> Option<Manifest> {
    serde_json::from_slice(&std::fs::read(dir.join(MANIFEST)).ok()?).ok()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    /// A fake build tree laid out like servers/ggml/build on macOS.
    pub(crate) fn fake_build(root: &Path) -> PathBuf {
        let b = root.join("build");
        std::fs::create_dir_all(b.join("ggml/src/ggml-metal")).unwrap();
        std::fs::write(b.join(exe(SERVER_BIN)), vec![1u8; 1000]).unwrap();
        std::fs::write(b.join(exe(ENCODER_BIN)), vec![2u8; 300]).unwrap();
        std::fs::write(b.join("zonos3-cli"), b"not copied").unwrap();
        std::fs::write(b.join("libzonos3.a"), b"not copied").unwrap();
        let lib = |n: &str| {
            if cfg!(target_os = "macos") {
                format!("lib{n}.0.dylib")
            } else if cfg!(windows) {
                format!("{n}.dll")
            } else {
                format!("lib{n}.so.0")
            }
        };
        std::fs::write(b.join("ggml/src/libggml-base.0.27.0.real"), vec![3u8; 50]).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(
            "libggml-base.0.27.0.real",
            b.join("ggml/src").join(lib("ggml-base")),
        )
        .unwrap();
        #[cfg(not(unix))]
        std::fs::write(b.join("ggml/src").join(lib("ggml-base")), vec![3u8; 50]).unwrap();
        std::fs::write(
            b.join("ggml/src/ggml-metal").join(lib("ggml-metal")),
            vec![4u8; 70],
        )
        .unwrap();
        // Versioned files and dev links are not what the binaries load.
        for skipped in [
            "libggml-cpu.0.27.0.dylib",
            "libggml-cpu.dylib",
            "libggml-cpu.so.0.27.0",
            "libggml-cpu.so",
        ] {
            std::fs::write(b.join("ggml/src").join(skipped), b"x").unwrap();
        }
        b
    }

    #[test]
    fn plans_binaries_and_libraries() {
        let tmp = tempfile::tempdir().unwrap();
        let b = fake_build(tmp.path());
        let plan = plan_copy(&b).unwrap();
        let names: Vec<_> = plan.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names.len(), 4, "{names:?}");
        assert_eq!(&names[..2], &[exe(SERVER_BIN), exe(ENCODER_BIN)]);
        // Symlinks count with the size of their target.
        assert_eq!(plan.iter().map(|f| f.size).sum::<u64>(), 1420);

        std::fs::remove_file(b.join(exe(ENCODER_BIN))).unwrap();
        let err = plan_copy(&b).unwrap_err();
        assert!(err.to_string().contains(ENCODER_BIN), "{err}");
    }

    /// A Visual Studio build: binaries and DLLs in `bin/Release`.
    #[cfg(windows)]
    #[test]
    fn plans_a_multi_config_windows_build() {
        let tmp = tempfile::tempdir().unwrap();
        let b = tmp.path().join("build");
        let out = b.join("bin").join("Release");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("zonos3-server.exe"), vec![1u8; 10]).unwrap();
        std::fs::write(out.join("spk-encoder-cli.exe"), vec![2u8; 20]).unwrap();
        std::fs::write(out.join("ggml.dll"), vec![3u8; 30]).unwrap();
        std::fs::write(out.join("ggml-vulkan.dll"), vec![4u8; 40]).unwrap();
        std::fs::write(out.join("zonos3.dll"), b"not ggml").unwrap();
        let plan = plan_copy(&b).unwrap();
        let names: Vec<_> = plan.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "zonos3-server.exe",
                "spk-encoder-cli.exe",
                "ggml-vulkan.dll",
                "ggml.dll"
            ]
        );
        assert_eq!(plan.iter().map(|f| f.size).sum::<u64>(), 100);
    }

    /// A bundle as the build script writes it: files and `manifest.json`.
    pub(crate) fn fake_bundle(root: &Path, server: &[u8]) -> PathBuf {
        let b = root.join("bundle");
        std::fs::create_dir_all(&b).unwrap();
        let lib = if cfg!(windows) {
            "ggml.dll"
        } else if cfg!(target_os = "macos") {
            "libggml.0.dylib"
        } else {
            "libggml.so.0"
        };
        let files: Vec<(String, Vec<u8>)> = vec![
            (exe(SERVER_BIN), server.to_vec()),
            (exe(ENCODER_BIN), vec![2u8; 300]),
            (lib.to_string(), vec![3u8; 50]),
        ];
        let mut listed = Vec::new();
        for (name, data) in &files {
            std::fs::write(b.join(name), data).unwrap();
            listed.push(serde_json::json!({
                "name": name,
                "size": data.len(),
                "sha256": crate::models::sha256_file(&b.join(name)).unwrap(),
            }));
        }
        let manifest = serde_json::json!({
            "name": "zonos3-mini-runtime",
            "upstream": {"repo": "https://github.com/Zyphra/ZONOS3-Mini", "commit": "a50e141"},
            "target": "test",
            "backend": "cpu",
            "build_flags": ["-DGGML_NATIVE=OFF"],
            "files": listed,
        });
        std::fs::write(
            b.join(BUNDLE_MANIFEST),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();
        b
    }

    #[test]
    fn the_bundle_comes_first_then_the_dev_build() {
        let tmp = tempfile::tempdir().unwrap();
        let bundle = fake_bundle(tmp.path(), &[1u8; 100]);
        let build = fake_build(tmp.path());
        assert_eq!(
            find_source(Some(&bundle), Some(&build)).unwrap(),
            RuntimeSource::Bundle(bundle.clone())
        );
        // A bundle folder without a manifest (a `tauri dev` resource path
        // that was never filled) is not a bundle.
        let empty = tmp.path().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert_eq!(
            find_source(Some(&empty), Some(&build)).unwrap(),
            RuntimeSource::DevBuild(build.clone())
        );
        // The build script's output named as the dev build is a bundle.
        assert_eq!(
            find_source(None, Some(&bundle)).unwrap(),
            RuntimeSource::Bundle(bundle)
        );
        let err = find_source(Some(&empty), Some(&tmp.path().join("nope"))).unwrap_err();
        assert!(matches!(err, EngineError::RuntimeInstall { .. }), "{err}");
    }

    #[test]
    fn bundle_manifests_are_checked() {
        let tmp = tempfile::tempdir().unwrap();
        let b = fake_bundle(tmp.path(), &[1u8; 100]);
        let (m, plan) = plan_bundle(&b).unwrap();
        assert_eq!(m.backend, "cpu");
        assert_eq!(plan.len(), 3);
        assert!(plan.iter().all(|f| f.sha256.is_some()));

        let path = b.join(BUNDLE_MANIFEST);
        let good: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let with = |f: &dyn Fn(&mut serde_json::Value)| {
            let mut v = good.clone();
            f(&mut v);
            std::fs::write(&path, serde_json::to_vec(&v).unwrap()).unwrap();
            plan_bundle(&b)
        };
        for name in ["../evil.dll", "sub/x.dll", "C:x.dll", "..", ".runtime.json"] {
            let err = with(&|v| v["files"][2]["name"] = name.into()).unwrap_err();
            assert!(err.to_string().contains("plain file name"), "{name}: {err}");
        }
        let err = with(&|v| v["files"][0]["sha256"] = "ABC".into()).unwrap_err();
        assert!(err.to_string().contains("SHA-256"), "{err}");
        let err = with(&|v| {
            v["files"].as_array_mut().unwrap().remove(1);
        })
        .unwrap_err();
        assert!(err.to_string().contains(ENCODER_BIN), "{err}");
        let err = with(&|v| v["files"][2]["size"] = 51.into()).unwrap_err();
        assert!(err.to_string().contains("wrong size"), "{err}");
    }

    #[tokio::test]
    async fn installs_from_a_bundle_with_hashes_and_refreshes_on_update() {
        let tmp = tempfile::tempdir().unwrap();
        let bundle = fake_bundle(tmp.path(), &[1u8; 100]);
        let dir = tmp.path().join("runtimes/zonos3-mini");
        let rt = Runtime::with_bundle(&dir, Some(bundle.clone()));
        assert!(rt.bundle_differs());
        let c = CancellationToken::new();
        assert!(rt.refresh_from_bundle(&c).await.unwrap());
        assert!(rt.is_installed());
        assert!(!rt.bundle_differs());
        assert_eq!(rt.backend().as_deref(), Some("cpu"));
        assert_eq!(rt.installed_bytes(), Some(450));
        assert!(!rt.refresh_from_bundle(&c).await.unwrap());

        // An app update ships another server: copied again.
        let other = tempfile::tempdir().unwrap();
        let newer = fake_bundle(other.path(), &[9u8; 120]);
        let rt2 = Runtime::with_bundle(&dir, Some(newer));
        assert!(rt2.bundle_differs());
        assert!(rt2.refresh_from_bundle(&c).await.unwrap());
        assert_eq!(std::fs::read(rt2.server_path()).unwrap(), vec![9u8; 120]);

        // A copy from a dev build differs from any bundle.
        let build = fake_build(tmp.path());
        let rt3 = Runtime::with_bundle(&dir, Some(bundle.clone()));
        rt3.install_from_build(&build, &|_, _, _| {}, &c)
            .await
            .unwrap();
        assert!(rt3.bundle_differs());

        // A bundle file changed after its manifest was written (same size):
        // the hash refuses it and the installed runtime stays.
        rt3.install_from_bundle(&bundle, &|_, _, _| {}, &c)
            .await
            .unwrap();
        std::fs::write(bundle.join(exe(SERVER_BIN)), [7u8; 100]).unwrap();
        let err = rt3
            .install_from_bundle(&bundle, &|_, _, _| {}, &c)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("SHA-256"), "{err}");
        assert!(rt3.is_installed());
        assert_eq!(std::fs::read(rt3.server_path()).unwrap(), vec![1u8; 100]);

        // Without a bundle nothing is refreshed.
        let plain = Runtime::new(&dir);
        assert!(!plain.bundle_differs());
        assert!(!plain.refresh_from_bundle(&c).await.unwrap());
    }

    #[test]
    fn build_dir_must_be_given_and_exist() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(dev_build_dir(Some(tmp.path())).unwrap(), tmp.path());
        let err = dev_build_dir(Some(&tmp.path().join("nope"))).unwrap_err();
        assert!(matches!(err, EngineError::RuntimeInstall { .. }));
        if std::env::var_os(BUILD_DIR_VAR).is_none() {
            let err = dev_build_dir(None).unwrap_err().to_string();
            assert!(err.contains(BUILD_DIR_VAR), "{err}");
        }
    }

    #[tokio::test]
    async fn installs_checks_and_replaces() {
        let tmp = tempfile::tempdir().unwrap();
        let b = fake_build(tmp.path());
        let rt = Runtime::new(tmp.path().join("runtimes/zonos3-mini"));
        assert!(!rt.is_installed());
        let events = Mutex::new(Vec::new());
        let cb = |d: u64, t: u64, f: &str| events.lock().unwrap().push((d, t, f.to_string()));
        rt.install_from_build(&b, &cb, &CancellationToken::new())
            .await
            .unwrap();
        assert!(rt.is_installed());
        assert_eq!(rt.installed_bytes(), Some(1420));
        assert_eq!(std::fs::read(rt.server_path()).unwrap(), vec![1u8; 1000]);
        let ev = events.lock().unwrap().clone();
        assert_eq!(ev.first().unwrap().0, 0);
        assert_eq!(ev.last().unwrap().0, 1420);
        assert!(ev.iter().all(|e| e.1 == 1420));
        // Libraries are real files next to the binaries.
        let lib = std::fs::read_dir(rt.dir())
            .unwrap()
            .flatten()
            .find(|e| e.file_name().to_string_lossy().contains("ggml-base"))
            .unwrap();
        assert!(lib.file_type().unwrap().is_file());
        let env = rt.library_env();
        assert_eq!(
            std::env::split_paths(&env[0].1).next().unwrap(),
            rt.dir().to_path_buf()
        );

        // A truncated file makes it incomplete; a new install repairs it.
        std::fs::write(rt.encoder_path(), b"x").unwrap();
        assert!(!rt.is_installed());
        rt.install_from_build(&b, &|_, _, _| {}, &CancellationToken::new())
            .await
            .unwrap();
        assert!(rt.is_installed());

        // Cancelled: the installed runtime stays, no staging left behind.
        let c = CancellationToken::new();
        c.cancel();
        let err = rt
            .install_from_build(&b, &|_, _, _| {}, &c)
            .await
            .unwrap_err();
        assert!(matches!(err, EngineError::Cancelled));
        assert!(rt.is_installed());
        let left: Vec<_> = std::fs::read_dir(tmp.path().join("runtimes"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(left, vec![std::ffi::OsString::from("zonos3-mini")]);
    }
}
