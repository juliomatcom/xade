//! The curated models, shipped with the app so the Local models screen renders with no network.
//! Sizes are baselines for the fit badge; the live file list from HuggingFace is authoritative.

use serde::Deserialize;

use crate::fit::{pick_best, DEFAULT_CONTEXT};
use crate::hardware::HardwareInfo;
use crate::LocalError;

const CATALOG_JSON: &str = include_str!("../assets/catalog.json");

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CatalogQuant {
    /// The variant id as HuggingFace names it, tuned prefix included (`UD-Q4_K_M`).
    pub id: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CatalogEntry {
    pub id: String,
    pub name: String,
    pub family: String,
    /// `owner/repo` on HuggingFace.
    pub repo: String,
    /// KV cache at `DEFAULT_CONTEXT`, for models whose cache is far from the default guess.
    #[serde(default)]
    pub kv_bytes: Option<u64>,
    pub quants: Vec<CatalogQuant>,
}

impl CatalogEntry {
    /// The quant to recommend on this machine, if any fits.
    pub fn best_quant(&self, hw: &HardwareInfo) -> Option<&CatalogQuant> {
        let candidates: Vec<(&str, u64)> = self
            .quants
            .iter()
            .map(|q| (q.id.as_str(), q.bytes))
            .collect();
        pick_best(&candidates, self.kv_bytes, hw).map(|i| &self.quants[i])
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catalog {
    pub entries: Vec<CatalogEntry>,
    /// Tokens of context every entry is sized for.
    pub context: u32,
}

impl Catalog {
    pub fn embedded() -> Result<Self, LocalError> {
        let entries = serde_json::from_str(CATALOG_JSON)
            .map_err(|e| LocalError::Parse(format!("catalog: {e}")))?;
        Ok(Self {
            entries,
            context: DEFAULT_CONTEXT,
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::hf::parse_repo_input;

    #[test]
    fn the_embedded_catalog_is_the_eight_verified_repos() {
        let catalog = Catalog::embedded().unwrap();
        let repos: Vec<_> = catalog.entries.iter().map(|e| e.repo.as_str()).collect();
        assert_eq!(
            repos,
            [
                "unsloth/Qwen3-4B-GGUF",
                "unsloth/Qwen3-8B-GGUF",
                "unsloth/Qwen3-14B-GGUF",
                "unsloth/Inkling-2-Mini-GGUF",
                "unsloth/Devstral-Small-2507-GGUF",
                "unsloth/Qwen3-Coder-30B-A3B-Instruct-GGUF",
                "unsloth/GLM-4-32B-0414-GGUF",
                "AtomicChat/Qwen4-35B-A3B-Uncensored-GGUF",
            ]
        );
        for entry in &catalog.entries {
            assert!(parse_repo_input(&entry.repo).is_ok(), "{}", entry.repo);
            assert!(!entry.quants.is_empty(), "{}", entry.id);
            assert!(entry.quants.iter().all(|q| q.bytes > 0));
        }
        let mut ids: Vec<_> = catalog.entries.iter().map(|e| e.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), catalog.entries.len(), "entry ids are unique");
    }

    #[test]
    fn the_best_quant_depends_on_the_machine() {
        let catalog = Catalog::embedded().unwrap();
        let devstral = catalog
            .entries
            .iter()
            .find(|e| e.id == "devstral-small-2507")
            .unwrap();
        let mac = HardwareInfo::apple_silicon("Apple M5 Pro", 48 * 1024 * 1024 * 1024);
        assert_eq!(devstral.best_quant(&mac).unwrap().id, "Q4_K_M");
        let rtx5080 = HardwareInfo::discrete_gpu(
            "RTX 5080",
            16 * 1024 * 1024 * 1024,
            32 * 1024 * 1024 * 1024,
            crate::hardware::AccelBackend::Cuda,
        );
        assert_eq!(devstral.best_quant(&rtx5080).unwrap().id, "IQ4_XS");
        let small = HardwareInfo::cpu_only("Linux", 8 * 1024 * 1024 * 1024);
        assert!(devstral.best_quant(&small).is_none());
    }
}
