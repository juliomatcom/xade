//! Helpers shared by the tests.

use crate::store::{model_id, InstalledFile, InstalledModel, LocalModelStore};

/// Installs a one-file model by hand.
pub(crate) fn seed(
    store: &LocalModelStore,
    owner: &str,
    repo: &str,
    variant: &str,
) -> InstalledModel {
    let dir = store.model_dir(owner, repo, variant).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    let filename = format!("{repo}-{variant}.gguf");
    std::fs::write(dir.join(&filename), b"gguf").unwrap();
    let model = InstalledModel {
        id: model_id(owner, repo, variant),
        name: format!("{repo} ({variant})"),
        repo: format!("{owner}/{repo}"),
        quant: variant.to_string(),
        files: vec![InstalledFile {
            filename,
            size_bytes: 4,
            sha256: None,
        }],
        total_bytes: 4,
        context_length: 32768,
        installed_at: 1,
        dir,
    };
    store.write_manifest(&model).unwrap();
    model
}
