//! What is installed under `<data dir>/local/`: models, the pinned runtime and OpenCode.
//!
//! ```text
//! models/<owner>--<repo>/<variant>/{manifest.json, *.gguf}
//! runtime/<tag>/{runtime.json, llama-server, libs}
//! opencode/<version>/{opencode.json, opencode}
//! run/<pid>.pid
//! ```
//! A model is installed once its `manifest.json` exists, and the manifest is written last: a
//! folder without one is a download in progress or abandoned, and is never listed.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::runtime_manifest::{exe_name, LLAMA_TAG, OPENCODE_VERSION};
use crate::server::ServerPool;
use crate::LocalError;

const MANIFEST: &str = "manifest.json";
pub(crate) const RUNTIME_JSON: &str = "runtime.json";
pub(crate) const OPENCODE_JSON: &str = "opencode.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledFile {
    pub filename: String,
    pub size_bytes: u64,
    pub sha256: Option<String>,
}

/// The manifest of an installed model, plus where it lives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledModel {
    /// `<owner>/<repo>:<variant>`, e.g. `unsloth/Inkling-2-Mini-GGUF:UD-Q4_K_M`.
    pub id: String,
    pub name: String,
    /// `<owner>/<repo>`.
    pub repo: String,
    /// The variant id (`UD-Q4_K_M`).
    pub quant: String,
    /// Shards in order.
    pub files: Vec<InstalledFile>,
    pub total_bytes: u64,
    pub context_length: u32,
    /// Seconds since the Unix epoch.
    pub installed_at: u64,
    #[serde(skip)]
    pub dir: PathBuf,
}

impl InstalledModel {
    /// The file `llama-server` loads: the first shard.
    pub fn first_file(&self) -> PathBuf {
        let first = self.files.first().map_or("", |f| f.filename.as_str());
        self.dir.join(first)
    }
}

/// A folder name made only of letters, digits, `.`, `_` and `-`: safe to join onto a path.
pub fn is_safe_component(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// A file name from a repo listing, safe as the last part of a local path: no separators, no
/// drive or stream colon, no control characters.
pub fn is_safe_file_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
}

/// The id of a model: `<owner>/<repo>:<variant>`.
pub fn model_id(owner: &str, repo: &str, variant: &str) -> String {
    format!("{owner}/{repo}:{variant}")
}

#[derive(Debug, Clone)]
pub struct LocalModelStore {
    root: PathBuf,
}

impl LocalModelStore {
    /// `root` is `<data dir>/local`.
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn run_dir(&self) -> PathBuf {
        self.root.join("run")
    }

    pub(crate) fn downloads_dir(&self) -> PathBuf {
        self.root.join("downloads")
    }

    pub(crate) fn runtime_dir(&self) -> PathBuf {
        self.root.join("runtime").join(LLAMA_TAG)
    }

    pub(crate) fn opencode_dir(&self) -> PathBuf {
        self.root.join("opencode").join(OPENCODE_VERSION)
    }

    /// Where a model's files go; refuses a name that could leave the models folder.
    pub fn model_dir(&self, owner: &str, repo: &str, variant: &str) -> Result<PathBuf, LocalError> {
        for part in [owner, repo, variant] {
            if !is_safe_component(part) {
                return Err(LocalError::Parse(format!("unsafe name: {part}")));
            }
        }
        Ok(self
            .root
            .join("models")
            .join(format!("{owner}--{repo}"))
            .join(variant))
    }

    /// Writes the manifest, which is what makes the model installed. Call it last.
    pub fn write_manifest(&self, model: &InstalledModel) -> Result<(), LocalError> {
        write_json(&model.dir.join(MANIFEST), model)
    }

    /// Every complete model: a manifest whose files are all there at the recorded size.
    pub fn list_installed(&self) -> Vec<InstalledModel> {
        let mut models = Vec::new();
        for repo_dir in read_dirs(&self.root.join("models")) {
            for dir in read_dirs(&repo_dir) {
                if let Some(model) = self.read_model(&dir) {
                    models.push(model);
                }
            }
        }
        models.sort_by(|a, b| a.id.cmp(&b.id));
        models
    }

    fn read_model(&self, dir: &Path) -> Option<InstalledModel> {
        let text = std::fs::read_to_string(dir.join(MANIFEST)).ok()?;
        let mut model: InstalledModel = match serde_json::from_str(&text) {
            Ok(model) => model,
            Err(e) => {
                tracing::debug!(dir = %dir.display(), error = %e, "unreadable model manifest");
                return None;
            }
        };
        model.dir = dir.to_path_buf();
        let complete = !model.files.is_empty()
            && model.files.iter().all(|f| {
                is_safe_file_name(&f.filename)
                    && std::fs::metadata(dir.join(&f.filename))
                        .is_ok_and(|m| m.is_file() && m.len() == f.size_bytes)
            });
        complete.then_some(model)
    }

    pub fn find_installed(&self, id: &str) -> Option<InstalledModel> {
        self.list_installed().into_iter().find(|m| m.id == id)
    }

    /// Removes an installed model. Refused while a session uses it; a server idling on it is
    /// stopped first.
    pub fn delete_model(&self, id: &str, pool: &ServerPool) -> Result<(), LocalError> {
        if pool.has_active_lease(id) {
            return Err(LocalError::ModelInUse(id.to_string()));
        }
        let Some(model) = self.find_installed(id) else {
            return Ok(());
        };
        pool.reap_if_idle(id);
        std::fs::remove_dir_all(&model.dir).map_err(|e| LocalError::io("removing the model", e))?;
        // `<owner>--<repo>` stays if another variant is in it; remove_dir only takes an empty one.
        if let Some(parent) = model.dir.parent() {
            let _ = std::fs::remove_dir(parent);
        }
        Ok(())
    }

    /// The installed `llama-server`.
    pub fn installed_runtime(&self) -> Option<PathBuf> {
        let dir = self.runtime_dir();
        let binary = dir.join(exe_name("llama-server"));
        (dir.join(RUNTIME_JSON).is_file() && binary.is_file()).then_some(binary)
    }

    /// The Xade-managed `opencode`.
    pub fn installed_opencode(&self) -> Option<PathBuf> {
        let dir = self.opencode_dir();
        let binary = dir.join(exe_name("opencode"));
        (dir.join(OPENCODE_JSON).is_file() && binary.is_file()).then_some(binary)
    }
}

fn read_dirs(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    dirs
}

pub(crate) fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), LocalError> {
    let text = serde_json::to_string_pretty(value)
        .map_err(|e| LocalError::Parse(format!("writing {}: {e}", path.display())))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| LocalError::io("writing a manifest", e))?;
    std::fs::rename(&tmp, path).map_err(|e| LocalError::io("writing a manifest", e))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::testing::seed;

    fn store() -> (tempfile::TempDir, LocalModelStore) {
        let tmp = tempfile::tempdir().unwrap();
        let store = LocalModelStore::new(tmp.path().join("local"));
        (tmp, store)
    }

    #[test]
    fn names_that_could_leave_the_folder_are_refused() {
        let (_tmp, store) = store();
        for bad in ["", ".", "..", "a/b", "a\\b", "a b", "../x", "a:b"] {
            assert!(!is_safe_component(bad), "{bad:?}");
            assert!(store.model_dir(bad, "r", "Q4").is_err());
            assert!(store.model_dir("o", bad, "Q4").is_err());
            assert!(store.model_dir("o", "r", bad).is_err());
        }
        assert!(store
            .model_dir("unsloth", "Inkling-2-Mini-GGUF", "UD-Q4_K_M")
            .is_ok());
        for bad in ["", "..", "a/b", "a\\b", "C:x", "a\0b"] {
            assert!(!is_safe_file_name(bad), "{bad:?}");
        }
        assert!(is_safe_file_name("Qwen3-8B-Q4_K_M-00001-of-00002.gguf"));
    }

    #[test]
    fn a_folder_without_a_manifest_is_not_installed() {
        let (_tmp, store) = store();
        let dir = store.model_dir("o", "r", "Q4_K_M").unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("r-Q4_K_M.gguf"), b"gguf").unwrap();
        std::fs::write(dir.join("r-Q4_K_M.gguf.part"), b"gg").unwrap();
        assert!(store.list_installed().is_empty());
        let model = seed(&store, "o", "r", "Q4_K_M");
        assert_eq!(store.list_installed(), vec![model]);
    }

    #[test]
    fn a_model_with_a_missing_or_resized_file_is_not_listed() {
        let (_tmp, store) = store();
        let model = seed(&store, "o", "r", "Q4_K_M");
        std::fs::write(model.first_file(), b"short!").unwrap();
        assert!(store.list_installed().is_empty());
        std::fs::remove_file(model.first_file()).unwrap();
        assert!(store.find_installed(&model.id).is_none());
    }

    #[test]
    fn find_and_list_see_every_variant_in_order() {
        let (_tmp, store) = store();
        seed(&store, "unsloth", "Qwen3-8B-GGUF", "Q8_0");
        seed(&store, "unsloth", "Qwen3-8B-GGUF", "Q4_K_M");
        seed(&store, "AtomicChat", "Q4", "AD-Q4_K_M");
        let ids: Vec<_> = store.list_installed().into_iter().map(|m| m.id).collect();
        assert_eq!(
            ids,
            [
                "AtomicChat/Q4:AD-Q4_K_M",
                "unsloth/Qwen3-8B-GGUF:Q4_K_M",
                "unsloth/Qwen3-8B-GGUF:Q8_0"
            ]
        );
        let found = store.find_installed("unsloth/Qwen3-8B-GGUF:Q8_0").unwrap();
        assert_eq!(found.quant, "Q8_0");
        assert!(found.first_file().ends_with("Qwen3-8B-GGUF-Q8_0.gguf"));
        assert!(store.find_installed("unsloth/nope:Q4_K_M").is_none());
    }

    #[test]
    fn the_runtime_and_opencode_count_only_with_their_marker_and_binary() {
        let (_tmp, store) = store();
        assert_eq!(store.installed_runtime(), None);
        assert_eq!(store.installed_opencode(), None);
        let dir = store.runtime_dir();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(exe_name("llama-server")), b"x").unwrap();
        assert_eq!(store.installed_runtime(), None, "no marker yet");
        std::fs::write(dir.join(RUNTIME_JSON), b"{}").unwrap();
        assert_eq!(
            store.installed_runtime(),
            Some(dir.join(exe_name("llama-server")))
        );
        let dir = store.opencode_dir();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(OPENCODE_JSON), b"{}").unwrap();
        assert_eq!(store.installed_opencode(), None, "no binary yet");
    }
}
