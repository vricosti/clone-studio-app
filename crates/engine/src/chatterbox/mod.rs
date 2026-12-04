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

//! Chatterbox Multilingual (Resemble AI) run by `chatterbox-server`, the
//! resident HTTP server of our ggml port (`vricosti/chatterbox.cpp`), on
//! 127.0.0.1. One process holds both models (T3 and S3Gen); a voice is one
//! profile file the server bakes from a reference recording.
//!
//! - the native binaries live under `<root>/runtimes/chatterbox/`, installed
//!   by the shared runtime installer ([`crate::zonos::runtime`]) from the
//!   app's bundle or a local build ([`BUILD_DIR_VAR`]);
//! - [`server`]: the [`TtsEngine`](crate::tts::TtsEngine) implementation.

pub mod server;

pub use server::{ChatterboxConfig, ChatterboxServer};

use crate::zonos::runtime::RuntimeSpec;

pub const SERVER_BIN: &str = "chatterbox-server";
/// Environment variable naming a local CMake build directory of
/// chatterbox.cpp (development: `tauri dev` has no bundle).
pub const BUILD_DIR_VAR: &str = "CLONE_STUDIO_CHATTERBOX_BUILD";

/// Size of the runtime, for display before anything is installed: the
/// Windows x64 Vulkan build of 2026-12-03 (the server and four ggml
/// libraries: 60.4 MB, 58 MB of it `ggml-vulkan.dll`). Not built elsewhere
/// yet: the same figure is shown until it is.
pub const RUNTIME_BYTES_ESTIMATE: u64 = 60_400_000;

/// The runtime of this kind.
pub const RUNTIME: RuntimeSpec = RuntimeSpec {
    model: "Chatterbox Multilingual",
    dir: "chatterbox",
    bins: &[SERVER_BIN],
    build_var: BUILD_DIR_VAR,
    build_hint: "the chatterbox-server target of github.com/vricosti/chatterbox.cpp, with CMake",
};

/// The entry this kind runs.
pub(crate) fn model() -> crate::ModelId {
    crate::ModelId::of_kind(crate::tts_models::EngineKind::ChatterboxServer).unwrap_or_default()
}
