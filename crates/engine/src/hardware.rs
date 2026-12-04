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

//! What this machine can run: its memory and graphics adapter, the models
//! that suit it, and a fingerprint that tells when the hardware changed.
//!
//! Rules from declared and measured figures only (each model's memory need,
//! the adapter's dedicated memory); no speed or quality claim.

use crate::llm::gpu::{CONTEXT_OVERHEAD_GEMMA4, MARGIN};
use crate::llm::memory::{self, MemoryFit};
use crate::llm::registry::{LLM_MODELS, LlmModel, default_llm_model};
use serde::Serialize;

/// Dedicated memory the voice and speech-to-text models hold on the same
/// adapter next to the language model (measured on Vulkan: ZONOS3-Mini 1.3 GB,
/// Qwen3-ASR 0.85 GB), rounded up.
pub const COMPANIONS_ON_GPU: u64 = 2_200_000_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gpu {
    /// As the display driver names it.
    pub name: String,
    pub memory_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hardware {
    pub total_memory_bytes: Option<u64>,
    /// A discrete adapter with its own memory. `None`: unknown, or memory
    /// shared with the system (then `total_memory_bytes` is the only bound).
    pub gpu: Option<Gpu>,
}

impl Hardware {
    pub fn probe() -> Self {
        Self {
            total_memory_bytes: memory::total_bytes(),
            gpu: crate::llm::gpu::adapter().map(|(name, memory_bytes)| Gpu { name, memory_bytes }),
        }
    }

    /// Stable across launches on the same hardware: the adapter's name and
    /// size, the system memory in whole GiB (a firmware update can move the
    /// byte count).
    pub fn fingerprint(&self) -> String {
        let gib = |b: u64| (b + (1 << 29)) >> 30;
        format!(
            "ram={};gpu={};vram={}",
            self.total_memory_bytes.map_or(0, gib),
            self.gpu.as_ref().map_or("", |g| g.name.as_str()),
            self.gpu.as_ref().map_or(0, |g| gib(g.memory_bytes)),
        )
    }

    /// A model needing `bytes` of system memory can load at all here.
    pub fn holds(&self, bytes: u64) -> bool {
        self.total_memory_bytes.is_none_or(|t| bytes <= t)
    }
}

/// A model does not fit this computer: what it needs and what the machine
/// has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TooLarge {
    pub need_bytes: u64,
    pub available_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
}

/// The rule of every model list: a model is too large when its need exceeds
/// the machine's total memory, or when the fit rule refuses it against the
/// memory available now. `None` when it fits or when its need is unknown.
pub fn too_large(
    need: Option<u64>,
    available: Option<u64>,
    total: Option<u64>,
) -> Option<TooLarge> {
    let need = need?;
    let over =
        total.is_some_and(|t| need > t) || memory::judge(need, available) == MemoryFit::DoesNotFit;
    over.then_some(TooLarge {
        need_bytes: need,
        available_bytes: available,
        total_bytes: total,
    })
}

/// [`too_large`] against this machine now.
pub fn too_large_here(need: Option<u64>) -> Option<TooLarge> {
    too_large(need, memory::available_bytes(), memory::total_bytes())
}

/// Whether a language model runs wholly on the adapter beside the voice and
/// speech-to-text models; `None` without a discrete adapter.
fn on_gpu(m: &LlmModel, hw: &Hardware) -> Option<bool> {
    let gpu = hw.gpu.as_ref()?;
    Some(m.file.size + CONTEXT_OVERHEAD_GEMMA4 + MARGIN + COMPANIONS_ON_GPU <= gpu.memory_bytes)
}

/// The local language model that suits this machine: the default when it
/// fits system memory with headroom and, on a discrete adapter, runs wholly
/// on it beside the other models; else the registry's next that does; else
/// the one needing the least memory (layers spilled to the CPU cost the
/// least with it).
pub fn recommended_llm(hw: &Hardware) -> &'static LlmModel {
    let default = default_llm_model();
    let ordered = std::iter::once(default).chain(LLM_MODELS.iter().filter(|m| m.id != default.id));
    let fits = |m: &&LlmModel| {
        memory::judge(m.approx_memory_bytes, hw.total_memory_bytes) == MemoryFit::Fits
            && on_gpu(m, hw).unwrap_or(true)
    };
    ordered.clone().find(fits).unwrap_or_else(|| {
        ordered
            .min_by_key(|m| m.approx_memory_bytes)
            .unwrap_or(default)
    })
}

/// How a voice model would run on a machine: what its catalogue entry
/// declares (`[hardware]`) against the runtime its engine kind has for the
/// platform and the graphics adapter found. A fact for the lists and the
/// assistant, never a refusal: installing stays the user's choice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Support {
    pub runs: Runs,
    /// The graphics backend it would use here (`metal`, `vulkan`, `cuda`),
    /// when [`Runs::Gpu`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<String>,
    /// The graphics backends the entry declares, whatever the machine.
    pub gpu_backends: Vec<String>,
    /// The entry declares it runs on the processor alone.
    pub cpu: bool,
    /// Dedicated video memory it holds on an adapter, when the entry says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_bytes: Option<u64>,
    /// The adapter found has less dedicated memory than that.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gpu_memory_short: bool,
    /// Where the entry's hardware facts come from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Runs {
    /// On the graphics adapter, with [`Support::backend`].
    Gpu,
    /// On the processor only here: slower.
    Cpu,
    /// Its engine kind has no runtime for this platform yet.
    NoRuntime,
    /// The entry declares nothing about hardware, or nothing that applies.
    Unknown,
}

/// What the support rule needs to know about the platform, besides the
/// adapter: a value, so the rule is tested for platforms other than the
/// build's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Platform {
    /// `std::env::consts::OS`.
    pub os: String,
    /// The graphics backend of the audio.cpp runtime available here (its
    /// pinned archive, or a local build); `None`: no runtime.
    pub audiocpp_backend: Option<String>,
}

impl Platform {
    pub fn here() -> Self {
        let local = std::env::var_os(crate::audiocpp::BUILD_DIR_VAR).map(|_| {
            std::env::var(crate::audiocpp::BUILD_BACKEND_VAR)
                .unwrap_or_else(|_| native_backend(std::env::consts::OS).to_string())
        });
        Self {
            os: std::env::consts::OS.to_string(),
            audiocpp_backend: local
                .or_else(|| crate::audiocpp::current_asset().map(|a| a.backend.to_string())),
        }
    }
}

/// The graphics backend the app's native runtimes are built with on `os`.
fn native_backend(os: &str) -> &'static str {
    if os == "macos" { "metal" } else { "vulkan" }
}

/// The graphics backend `kind`'s runtime offers on the platform, if any,
/// and whether the kind has a runtime there at all.
fn runtime_backend(
    m: &crate::tts_models::Manifest,
    hw: &Hardware,
    on: &Platform,
) -> (bool, Option<String>) {
    use crate::tts_models::EngineKind as K;
    match m.engine {
        K::AudiocppServer => (on.audiocpp_backend.is_some(), on.audiocpp_backend.clone()),
        K::ZonosServer | K::ChatterboxServer => (true, Some(native_backend(&on.os).to_string())),
        // A Python environment: the devices the entry lists, where the
        // platform has them (Metal through `mps`; CUDA on an NVIDIA adapter).
        K::PythonHost | K::OmnivoiceSidecar => {
            let has = |d: &str| m.devices.iter().any(|x| x == d);
            let nvidia = hw
                .gpu
                .as_ref()
                .is_some_and(|g| g.name.to_lowercase().contains("nvidia"));
            let backend = if on.os == "macos" && has("mps") {
                Some("metal")
            } else if has("cuda") && nvidia {
                Some("cuda")
            } else {
                None
            };
            (true, backend.map(str::to_string))
        }
    }
}

/// [`Support`] of `m` on `hw` and `on`.
pub fn support_on(m: &crate::tts_models::Manifest, hw: &Hardware, on: &Platform) -> Support {
    let (runtime, backend) = runtime_backend(m, hw, on);
    let declared = m.hardware.as_ref();
    let gpu_backends = declared.map(|h| h.gpu.clone()).unwrap_or_default();
    let cpu = declared.is_some_and(|h| h.cpu);
    let gpu_bytes = declared.and_then(|h| h.gpu_bytes);
    // The runtime's backend counts only when the entry declares it.
    let backend = backend.filter(|b| gpu_backends.contains(b));
    let runs = match (runtime, declared, &backend) {
        (false, _, _) => Runs::NoRuntime,
        (_, None, _) => Runs::Unknown,
        (_, Some(_), Some(_)) => Runs::Gpu,
        (_, Some(_), None) if cpu => Runs::Cpu,
        _ => Runs::Unknown,
    };
    Support {
        backend: (runs == Runs::Gpu).then_some(backend).flatten(),
        gpu_memory_short: runs == Runs::Gpu
            && gpu_bytes
                .zip(hw.gpu.as_ref())
                .is_some_and(|(need, g)| need > g.memory_bytes),
        runs,
        gpu_backends,
        cpu,
        gpu_bytes,
        note: declared.map(|h| h.note.clone()),
    }
}

/// [`support_on`] this machine. The adapter and the platform are read
/// once: neither changes while the app runs.
pub fn support(m: &crate::tts_models::Manifest) -> Support {
    static HERE: std::sync::LazyLock<(Hardware, Platform)> =
        std::sync::LazyLock::new(|| (Hardware::probe(), Platform::here()));
    support_on(m, &HERE.0, &HERE.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1_000_000_000;

    fn hw(ram: u64, vram: Option<u64>) -> Hardware {
        Hardware {
            total_memory_bytes: Some(ram * GB),
            gpu: vram.map(|v| Gpu {
                name: "Test adapter".into(),
                memory_bytes: v * GB,
            }),
        }
    }

    fn smallest() -> &'static LlmModel {
        LLM_MODELS
            .iter()
            .min_by_key(|m| m.approx_memory_bytes)
            .unwrap()
    }

    #[test]
    fn the_default_is_kept_where_it_fits() {
        assert_eq!(
            recommended_llm(&Hardware::default()).id,
            default_llm_model().id
        );
        assert_eq!(recommended_llm(&hw(32, None)).id, default_llm_model().id);
        assert_eq!(
            recommended_llm(&hw(32, Some(24))).id,
            default_llm_model().id
        );
    }

    #[test]
    fn a_small_adapter_or_little_memory_gets_a_lighter_model() {
        assert_eq!(recommended_llm(&hw(32, Some(8))).id, smallest().id);
        assert_eq!(recommended_llm(&hw(8, None)).id, smallest().id);
        assert_ne!(smallest().id, default_llm_model().id);
    }

    #[test]
    fn a_model_is_too_large_over_the_total_or_refused_by_the_fit_rule() {
        assert_eq!(too_large(None, Some(GB), Some(8 * GB)), None);
        assert_eq!(too_large(Some(4 * GB), Some(8 * GB), Some(16 * GB)), None);
        // Unknown memory never warns.
        assert_eq!(too_large(Some(40 * GB), None, None), None);
        let over = too_large(Some(10 * GB), Some(6 * GB), Some(8 * GB)).unwrap();
        assert_eq!((over.need_bytes, over.total_bytes), (10 * GB, Some(8 * GB)));
        // Under three quarters of the need available: the fit rule refuses.
        assert!(too_large(Some(10 * GB), Some(7 * GB), Some(32 * GB)).is_some());
        assert!(too_large(Some(10 * GB), Some(8 * GB), Some(32 * GB)).is_none());
    }

    #[test]
    fn the_fingerprint_follows_the_adapter_and_not_a_few_bytes() {
        let a = hw(32, Some(8));
        let mut b = a.clone();
        b.total_memory_bytes = Some(32 * GB + 4096);
        assert_eq!(a.fingerprint(), b.fingerprint());
        assert_ne!(a.fingerprint(), hw(32, Some(16)).fingerprint());
        let mut c = a.clone();
        c.gpu.as_mut().unwrap().name = "Another adapter".into();
        assert_ne!(a.fingerprint(), c.fingerprint());
    }

    fn entry(id: &str) -> &'static crate::tts_models::Manifest {
        crate::tts_models::entry(id).unwrap()
    }

    fn platform(os: &str, audiocpp: Option<&str>) -> Platform {
        Platform {
            os: os.into(),
            audiocpp_backend: audiocpp.map(str::to_string),
        }
    }

    #[test]
    fn support_follows_the_entry_the_runtime_and_the_adapter() {
        let windows = platform("windows", Some("vulkan"));
        // audio.cpp on its pinned Vulkan archive, a model measured there.
        let ming = support_on(entry("ming-3.0-tts-0.5b"), &hw(32, Some(8)), &windows);
        assert_eq!(
            (ming.runs, ming.backend.as_deref()),
            (Runs::Gpu, Some("vulkan"))
        );
        assert!(ming.cpu && !ming.gpu_memory_short);
        // No archive and no local build for the platform: nothing to run it.
        let none = support_on(
            entry("ming-3.0-tts-0.5b"),
            &hw(32, None),
            &platform("linux", None),
        );
        assert_eq!((none.runs, none.backend), (Runs::NoRuntime, None));
        // A backend the entry does not declare is not claimed for it.
        let metal = support_on(
            entry("ming-3.0-tts-0.5b"),
            &hw(16, None),
            &platform("macos", Some("metal")),
        );
        assert_eq!(metal.runs, Runs::Cpu);
        // A Python entry that lists the processor only.
        let kokoro = support_on(entry("kokoro"), &hw(32, Some(8)), &windows);
        assert_eq!((kokoro.runs, kokoro.backend), (Runs::Cpu, None));
        // An adapter smaller than the video memory the entry measured.
        let chatterbox = support_on(entry("chatterbox-mtl"), &hw(32, Some(2)), &windows);
        assert!(chatterbox.runs == Runs::Gpu && chatterbox.gpu_memory_short);
    }

    /// Every shipped entry says what it runs on, with where that comes from.
    #[test]
    fn every_shipped_entry_declares_its_hardware() {
        for m in crate::tts_models::entries() {
            let h = m.hardware.as_ref().unwrap_or_else(|| panic!("{}", m.id));
            assert!(h.note.len() >= 20, "{}", m.id);
        }
    }
}
