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
}
