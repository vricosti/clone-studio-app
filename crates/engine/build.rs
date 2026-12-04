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

//! Windows with the `vulkan` feature: where `vulkan-1.lib` is.
//!
//! transcribe-cpp-sys 0.4.2 builds ggml's Vulkan backend against the SDK
//! (`VULKAN_SDK`) but asks the linker for `vulkan-1` by name only (its link
//! manifest lists it among the system libraries), and MSVC's `link.exe`
//! does not look in the SDK: every binary failed with LNK1181. The SDK's
//! `Lib` folder is added to the search path here, which Cargo passes on to
//! every binary that links this crate.

fn main() {
    println!("cargo:rerun-if-env-changed=VULKAN_SDK");
    let windows = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
    if !windows || std::env::var_os("CARGO_FEATURE_VULKAN").is_none() {
        return;
    }
    match std::env::var_os("VULKAN_SDK") {
        Some(sdk) => {
            let lib = std::path::Path::new(&sdk).join("Lib");
            println!("cargo:rustc-link-search=native={}", lib.display());
        }
        None => println!(
            "cargo:warning=feature vulkan without VULKAN_SDK: vulkan-1.lib will not be found"
        ),
    }
}
