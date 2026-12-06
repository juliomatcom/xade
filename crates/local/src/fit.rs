//! Whether a model fits this machine, and which quant of it to offer.

use crate::hardware::HardwareInfo;
use crate::hf::{bare_quant, GgufVariant};

/// Tokens the server is started with. OpenCode's system prompt alone is about 10k.
pub const DEFAULT_CONTEXT: u32 = 32768;

const GIB: u64 = 1024 * 1024 * 1024;
/// KV cache at `DEFAULT_CONTEXT` with `q8_0` keys and values, when a model does not say.
const DEFAULT_KV_BYTES: u64 = 2 * GIB;
/// Compute buffers and the runtime itself.
const OVERHEAD_BYTES: u64 = GIB;
/// Share of RAM a model may use when it runs from system memory.
const RAM_PERCENT: u64 = 75;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FitStatus {
    /// Fits in GPU memory.
    Fits,
    /// Runs, but slower: partly or wholly from system memory.
    Tight {
        reason: &'static str,
    },
    TooLarge,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FitResult {
    pub status: FitStatus,
    /// What the model needs in memory.
    pub estimated_bytes: u64,
}

/// Memory a model needs to run: its file, the KV cache and the runtime.
pub fn estimate_bytes(model_bytes: u64, kv_bytes: Option<u64>) -> u64 {
    model_bytes
        .saturating_add(kv_bytes.unwrap_or(DEFAULT_KV_BYTES))
        .saturating_add(OVERHEAD_BYTES)
}

pub fn evaluate_fit(model_bytes: u64, kv_bytes: Option<u64>, hw: &HardwareInfo) -> FitResult {
    let estimated = estimate_bytes(model_bytes, kv_bytes);
    let ram_share = hw.ram_bytes / 100 * RAM_PERCENT;
    let status = match hw.vram_bytes {
        Some(vram) if estimated <= vram => FitStatus::Fits,
        // One pool: what the GPU cannot take, the CPU cannot either.
        Some(_) if hw.unified_memory => FitStatus::TooLarge,
        Some(vram) if estimated <= vram.saturating_add(ram_share) => FitStatus::Tight {
            reason: "Partial offload — slower",
        },
        Some(_) => FitStatus::TooLarge,
        None if estimated <= ram_share => FitStatus::Tight {
            reason: "CPU only — slow",
        },
        None => FitStatus::TooLarge,
    };
    FitResult {
        status,
        estimated_bytes: estimated,
    }
}

/// Quants in the order we offer them; anything else ranks after these.
const PRIORITY: [&str; 7] = [
    "Q4_K_M", "Q5_K_M", "Q6_K", "Q8_0", "IQ4_XS", "Q4_K_S", "Q3_K_M",
];

fn rank(id: &str) -> usize {
    let bare = bare_quant(id);
    PRIORITY
        .iter()
        .position(|q| *q == bare)
        .unwrap_or(PRIORITY.len())
}

/// The index of the quant to recommend among `(id, model bytes)` candidates: of those that
/// `Fits`, the best by priority (a tuned `UD-` / `AD-` build before the plain one), else the
/// largest. When none fits but some run `Tight` (a CPU-only machine), the same choice among
/// those. `None` when nothing runs at all.
pub fn pick_best(
    candidates: &[(&str, u64)],
    kv_bytes: Option<u64>,
    hw: &HardwareInfo,
) -> Option<usize> {
    candidates
        .iter()
        .enumerate()
        .filter_map(|(i, (id, bytes))| {
            let tier = match evaluate_fit(*bytes, kv_bytes, hw).status {
                FitStatus::Fits => 0,
                FitStatus::Tight { .. } => 1,
                FitStatus::TooLarge => return None,
            };
            let ranked = rank(id);
            // Unranked quants: the largest wins. Ranked: priority, then tuned before plain.
            let key = if ranked == PRIORITY.len() {
                (tier, ranked, 0, u64::MAX - *bytes)
            } else {
                (tier, ranked, usize::from(bare_quant(id) == *id), 0)
            };
            Some((key, i))
        })
        .min_by_key(|(key, _)| *key)
        .map(|(_, i)| i)
}

/// [`pick_best`] over a repo's variants.
pub fn pick_best_variant<'a>(
    variants: &'a [GgufVariant],
    kv_bytes: Option<u64>,
    hw: &HardwareInfo,
) -> Option<&'a GgufVariant> {
    let candidates: Vec<(&str, u64)> = variants
        .iter()
        .map(|v| (v.id.as_str(), v.total_bytes))
        .collect();
    pick_best(&candidates, kv_bytes, hw).map(|i| &variants[i])
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::catalog::Catalog;
    use crate::hardware::AccelBackend;

    fn status(hw: &HardwareInfo, entry: &str, quant: &str) -> FitStatus {
        let catalog = Catalog::embedded().unwrap();
        let entry = catalog.entries.iter().find(|e| e.id == entry).unwrap();
        let q = entry.quants.iter().find(|q| q.id == quant).unwrap();
        evaluate_fit(q.bytes, entry.kv_bytes, hw).status
    }

    fn tight(reason: &'static str) -> FitStatus {
        FitStatus::Tight { reason }
    }

    #[test]
    fn an_11_gb_cpu_box_runs_small_models_slowly_and_nothing_bigger() {
        let hw = HardwareInfo::cpu_only("Linux aarch64", 11 * GIB);
        assert_eq!(status(&hw, "qwen3-4b", "Q4_K_M"), tight("CPU only — slow"));
        assert_eq!(status(&hw, "qwen3-8b", "Q4_K_M"), tight("CPU only — slow"));
        assert_eq!(status(&hw, "qwen3-8b", "Q8_0"), FitStatus::TooLarge);
        assert_eq!(status(&hw, "qwen3-14b", "Q4_K_M"), FitStatus::TooLarge);
        assert_eq!(
            status(&hw, "devstral-small-2507", "Q4_K_M"),
            FitStatus::TooLarge
        );
    }

    #[test]
    fn a_16_gb_mac_fits_the_8b_and_not_the_14b() {
        let hw = HardwareInfo::apple_silicon("Apple M4", 16 * GIB);
        assert_eq!(status(&hw, "qwen3-4b", "Q4_K_M"), FitStatus::Fits);
        assert_eq!(status(&hw, "qwen3-8b", "Q4_K_M"), FitStatus::Fits);
        assert_eq!(status(&hw, "qwen3-8b", "Q8_0"), FitStatus::Fits);
        // One pool: no partial offload on unified memory.
        assert_eq!(status(&hw, "qwen3-14b", "Q4_K_M"), FitStatus::TooLarge);
    }

    #[test]
    fn a_48_gb_mac_fits_qwen4_and_a_32_gb_mac_does_not() {
        let hw48 = HardwareInfo::apple_silicon("Apple M5 Pro", 48 * GIB);
        assert_eq!(
            status(&hw48, "devstral-small-2507", "Q4_K_M"),
            FitStatus::Fits
        );
        assert_eq!(
            status(&hw48, "qwen3-coder-30b-a3b", "Q4_K_M"),
            FitStatus::Fits
        );
        assert_eq!(status(&hw48, "glm-4-32b", "Q4_K_M"), FitStatus::Fits);
        assert_eq!(
            status(&hw48, "qwen4-35b-a3b-uncensored", "AD-IQ3_S"),
            FitStatus::Fits
        );
        let hw32 = HardwareInfo::apple_silicon("Apple M5 Pro", 32 * GIB);
        assert_eq!(
            status(&hw32, "qwen4-35b-a3b-uncensored", "AD-IQ3_S"),
            FitStatus::TooLarge
        );
    }

    #[test]
    fn a_24_gb_nvidia_card_offloads_what_does_not_fit() {
        let hw = HardwareInfo::discrete_gpu("RTX 4090", 24 * GIB, 32 * GIB, AccelBackend::Cuda);
        assert_eq!(status(&hw, "qwen3-14b", "Q8_0"), FitStatus::Fits);
        assert_eq!(status(&hw, "glm-4-32b", "Q4_K_M"), FitStatus::Fits);
        assert_eq!(
            status(&hw, "qwen4-35b-a3b-uncensored", "AD-IQ3_S"),
            tight("Partial offload — slower")
        );
        let small = HardwareInfo::discrete_gpu("GTX", 8 * GIB, 8 * GIB, AccelBackend::Cuda);
        assert_eq!(
            status(&small, "qwen3-coder-30b-a3b", "Q8_0"),
            FitStatus::TooLarge
        );
    }

    #[test]
    fn the_estimate_adds_kv_and_overhead_and_a_catalog_kv_overrides_the_default() {
        assert_eq!(estimate_bytes(10 * GIB, None), 13 * GIB);
        assert_eq!(estimate_bytes(10 * GIB, Some(5 * GIB)), 16 * GIB);
        let hw = HardwareInfo::apple_silicon("Apple M4", 16 * GIB);
        assert_eq!(evaluate_fit(5 * GIB, None, &hw).status, FitStatus::Fits);
        assert_eq!(
            evaluate_fit(5 * GIB, Some(8 * GIB), &hw).status,
            FitStatus::TooLarge
        );
    }

    fn variant(id: &str, gib: u64) -> GgufVariant {
        GgufVariant {
            id: id.into(),
            quant: bare_quant(id).into(),
            files: Vec::new(),
            total_bytes: gib * GIB,
        }
    }

    #[test]
    fn the_best_fitting_quant_follows_the_priority_then_the_largest() {
        let hw = HardwareInfo::apple_silicon("Apple M5 Pro", 48 * GIB);
        let all = [
            variant("Q8_0", 16),
            variant("Q4_K_M", 9),
            variant("Q6_K", 12),
            variant("BF16", 40),
        ];
        // Q4_K_M leads the priority; BF16 does not fit.
        assert_eq!(pick_best_variant(&all, None, &hw).unwrap().id, "Q4_K_M");
        // When Q4_K_M and Q5_K_M do not exist, the next in line.
        let without = [variant("Q8_0", 16), variant("Q6_K", 12)];
        assert_eq!(pick_best_variant(&without, None, &hw).unwrap().id, "Q6_K");
        // Tuned before plain at the same quant.
        let both = [variant("Q4_K_M", 9), variant("UD-Q4_K_M", 10)];
        assert_eq!(pick_best_variant(&both, None, &hw).unwrap().id, "UD-Q4_K_M");
        // Only unranked quants fit: the largest.
        let odd = [variant("UD-Q6_K_XL", 20), variant("Q2_K", 8)];
        assert_eq!(pick_best_variant(&odd, None, &hw).unwrap().id, "UD-Q6_K_XL");
        // Nothing fits in GPU memory but some run Tight (CPU only): the same choice among those.
        let cpu = HardwareInfo::cpu_only("Linux", 16 * GIB);
        let tight = [
            variant("Q8_0", 8),
            variant("Q4_K_M", 5),
            variant("Q6_K", 30),
        ];
        assert_eq!(pick_best_variant(&tight, None, &cpu).unwrap().id, "Q4_K_M");
        // Nothing fits.
        let huge = [variant("Q4_K_M", 60)];
        assert!(pick_best_variant(&huge, None, &hw).is_none());
        assert!(pick_best_variant(&[], None, &hw).is_none());
    }
}
