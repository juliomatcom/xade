//! The Local models screen's state and its background work. Every disk, network and download
//! call runs on a worker and comes back as a [`LocalMsg`]; the screen itself is in
//! `local_models/modal.rs`.

pub mod modal;

use std::sync::Arc;

use xade_core::ProviderId;
use xade_local::catalog::{Catalog, CatalogEntry};
use xade_local::download::{
    download_model, install_opencode, install_runtime, DownloadCancel, DownloadProgress,
};
use xade_local::fit::{evaluate_fit, pick_best_variant, FitStatus};
use xade_local::hardware::HardwareInfo;
use xade_local::hf::{parse_repo_input, GgufVariant};
use xade_local::store::InstalledModel;
use xade_local::{LocalError, LocalProvider};

use crate::app::{App, Bridge, UiMsg};

/// What a worker reports back to the screen.
#[derive(Debug)]
pub enum LocalMsg {
    /// The installed models, read from disk.
    Installed(Vec<InstalledModel>),
    /// The hardware probe finished; the screen reads it from the provider.
    Hardware,
    /// A repo's variants, or why they could not be listed.
    Fetched {
        seq: u64,
        result: Result<(String, String, Vec<GgufVariant>), String>,
    },
    /// An install moved to its next stage.
    Stage {
        job: u64,
        label: String,
    },
    Progress {
        job: u64,
        progress: DownloadProgress,
    },
    Finished {
        job: u64,
        outcome: Outcome,
    },
    Deleted(Result<(), String>),
}

#[derive(Debug)]
pub enum Outcome {
    Done,
    Cancelled,
    Failed(String),
}

/// What to install.
#[derive(Debug, Clone)]
pub enum InstallSource {
    /// A curated model: the repo's live file list is read first and `quant` picked from it.
    Catalog {
        repo: String,
        quant: String,
        kv_bytes: Option<u64>,
    },
    /// A variant the user already sees.
    Variant { repo: String, variant: GgufVariant },
}

#[derive(Debug, Default, PartialEq)]
pub enum FetchState {
    #[default]
    Idle,
    Loading(u64),
    Done {
        owner: String,
        repo: String,
        variants: Vec<GgufVariant>,
    },
    Failed(String),
}

/// The install in progress.
#[derive(Debug)]
pub struct Job {
    pub id: u64,
    pub label: String,
    pub progress: Option<DownloadProgress>,
    pub cancel: DownloadCancel,
}

/// The screen's two pages: what to install, and what is installed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum LocalModelsTab {
    #[default]
    Browse,
    Installed,
}

#[derive(Debug, Default)]
pub struct LocalModelsVm {
    pub tab: LocalModelsTab,
    pub catalog: Vec<CatalogEntry>,
    pub installed: Vec<InstalledModel>,
    pub hf_input: String,
    pub fetch: FetchState,
    pub show_too_large: bool,
    pub job: Option<Job>,
    /// A cancelled install whose worker has not stopped yet. Nothing new starts until it has:
    /// both would write the same partial file.
    pub draining: Option<u64>,
    pub error: Option<String>,
    /// The model whose Delete asked for a confirmation.
    pub confirm_delete: Option<String>,
    next_job: u64,
    next_fetch: u64,
}

impl LocalModelsVm {
    pub fn new() -> Self {
        let catalog = Catalog::embedded().map(|c| c.entries).unwrap_or_else(|e| {
            tracing::error!(error = %e, "the Local model catalog is unreadable");
            Vec::new()
        });
        Self {
            catalog,
            ..Self::default()
        }
    }

    /// An install is running, or a cancelled one is still stopping.
    pub fn busy(&self) -> bool {
        self.job.is_some() || self.draining.is_some()
    }
}

/// One curated model, as the screen shows it on this machine.
#[derive(Debug, PartialEq)]
pub struct CatalogRow {
    pub name: String,
    pub family: String,
    pub repo: String,
    /// The quant on offer: the best that runs, else the smallest.
    pub quant: String,
    pub bytes: u64,
    pub fit: FitStatus,
    pub recommended: bool,
    pub installed: bool,
    pub kv_bytes: Option<u64>,
}

pub fn catalog_rows(
    catalog: &[CatalogEntry],
    hw: &HardwareInfo,
    installed: &[InstalledModel],
) -> Vec<CatalogRow> {
    let mut rows: Vec<CatalogRow> = catalog
        .iter()
        .filter_map(|entry| {
            let quant = entry
                .best_quant(hw)
                .or_else(|| entry.quants.iter().min_by_key(|q| q.bytes))?;
            Some(CatalogRow {
                name: entry.name.clone(),
                family: entry.family.clone(),
                repo: entry.repo.clone(),
                quant: quant.id.clone(),
                bytes: quant.bytes,
                fit: evaluate_fit(quant.bytes, entry.kv_bytes, hw).status,
                recommended: false,
                installed: installed
                    .iter()
                    .any(|m| m.repo == entry.repo && m.quant == quant.id),
                kv_bytes: entry.kv_bytes,
            })
        })
        .collect();
    // Order best-for-hardware first: Compatible before Slower before Too large. On GPUs / unified
    // memory, surface the strongest fitting models first; on CPU-only boxes, surface the smallest
    // (fastest) models first.
    let cpu_only = hw.vram_bytes.is_none();
    let tier = |fit: &FitStatus| match fit {
        FitStatus::Fits => 0u8,
        FitStatus::Tight { .. } => 1,
        FitStatus::TooLarge => 2,
    };
    rows.sort_by(|a, b| {
        tier(&a.fit).cmp(&tier(&b.fit)).then_with(|| {
            if cpu_only || a.fit == FitStatus::TooLarge {
                a.bytes.cmp(&b.bytes)
            } else {
                b.bytes.cmp(&a.bytes)
            }
        })
    });
    if let Some(best) = rows.iter_mut().find(|r| r.fit != FitStatus::TooLarge) {
        best.recommended = true;
    }
    rows
}

/// One variant of a fetched repo.
#[derive(Debug, PartialEq)]
pub struct VariantRow {
    pub variant: GgufVariant,
    pub fit: FitStatus,
    pub installed: bool,
    pub recommended: bool,
}

pub fn variant_rows(
    owner: &str,
    repo: &str,
    variants: &[GgufVariant],
    hw: &HardwareInfo,
    installed: &[InstalledModel],
) -> Vec<VariantRow> {
    let best = pick_best_variant(variants, None, hw).map(|v| v.id.clone());
    let slug = format!("{owner}/{repo}");
    let mut rows: Vec<VariantRow> = variants
        .iter()
        .map(|v| VariantRow {
            fit: evaluate_fit(v.total_bytes, None, hw).status,
            installed: installed.iter().any(|m| m.repo == slug && m.quant == v.id),
            recommended: best.as_deref() == Some(v.id.as_str()),
            variant: v.clone(),
        })
        .collect();
    rows.sort_by_key(|r| r.variant.total_bytes);
    rows
}

/// `16.6 GB`.
pub fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}

/// `Inkling-2-Mini-GGUF` as `Inkling-2-Mini`.
fn short_repo(repo: &str) -> &str {
    let name = repo.rsplit('/').next().unwrap_or(repo);
    name.strip_suffix("-GGUF").unwrap_or(name)
}

fn variant_not_found(repo: &str, quant: &str) -> LocalError {
    LocalError::Parse((crate::i18n::t().agents.local_variant_not_found)(
        repo, quant,
    ))
}

/// The whole install, on a worker: OpenCode and `llama-server` if missing, the repo's live file
/// list for a curated model, then the model itself.
#[allow(clippy::too_many_arguments)]
fn run_install(
    local: Arc<LocalProvider>,
    source: InstallSource,
    job: u64,
    cancel: DownloadCancel,
    bridge: Bridge,
    rt: tokio::runtime::Handle,
    token: Option<String>,
) {
    let t = &crate::i18n::t().agents;
    let stage = |label: String| bridge.send(UiMsg::Local(LocalMsg::Stage { job, label }));
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let progress_bridge = bridge.clone();
    rt.spawn(async move {
        while let Some(progress) = rx.recv().await {
            progress_bridge.send(UiMsg::Local(LocalMsg::Progress { job, progress }));
        }
    });
    let check = || {
        if cancel.is_cancelled() {
            Err(LocalError::Cancelled)
        } else {
            Ok(())
        }
    };
    let result = (|| -> Result<(), LocalError> {
        let store = local.store();
        if store.installed_opencode().is_none() {
            stage(t.local_installing_opencode.into());
            install_opencode(store, &tx, &cancel)?;
        }
        check()?;
        if store.installed_runtime().is_none() {
            stage(t.local_installing_runtime.into());
            install_runtime(store, local.hardware(), &tx, &cancel)?;
        }
        check()?;
        let (repo, variant) = match source {
            InstallSource::Variant { repo, variant } => (repo, variant),
            InstallSource::Catalog {
                repo,
                quant,
                kv_bytes,
            } => {
                stage((t.local_resolving)(short_repo(&repo)));
                let (owner, name) = parse_repo_input(&repo)?;
                let variants = local.fetch_repo(&owner, &name, token.as_deref())?;
                check()?;
                let variant = variants
                    .iter()
                    .find(|v| v.id == quant)
                    .or_else(|| pick_best_variant(&variants, kv_bytes, local.hardware()))
                    .cloned()
                    .ok_or_else(|| variant_not_found(&repo, &quant))?;
                (repo, variant)
            }
        };
        stage((t.local_downloading)(short_repo(&repo), &variant.id));
        download_model(store, &repo, &variant, token.as_deref(), &tx, &cancel)?;
        Ok(())
    })();
    drop(tx);
    let outcome = match result {
        Ok(()) => Outcome::Done,
        Err(LocalError::Cancelled) => Outcome::Cancelled,
        Err(e) => Outcome::Failed(e.to_string()),
    };
    local.refresh_models();
    bridge.send(UiMsg::Local(LocalMsg::Finished { job, outcome }));
}

/// `HF_TOKEN` from the environment, for gated repos. Never logged, stored or shown.
fn hf_token() -> Option<String> {
    std::env::var("HF_TOKEN").ok().filter(|t| !t.is_empty())
}

impl App {
    /// Opens the screen and refreshes what it shows, off the UI thread.
    pub fn open_local_models_modal(&mut self) {
        self.status_open = false;
        self.local_models_open = true;
        self.refresh_local_models();
    }

    /// Reads the installed models, and probes the hardware if that has not happened yet.
    pub fn refresh_local_models(&self) {
        let Some(local) = self.local.clone() else {
            return;
        };
        let bridge = self.bridge.clone();
        self.rt.spawn_blocking(move || {
            bridge.send(UiMsg::Local(LocalMsg::Installed(
                local.store().list_installed(),
            )));
            if local.hardware_if_known().is_none() {
                local.hardware();
                bridge.send(UiMsg::Local(LocalMsg::Hardware));
            }
        });
    }

    /// Lists a HuggingFace repo's GGUF variants (an `owner/repo` or a URL).
    pub fn fetch_local_repo(&mut self) {
        let Some(local) = self.local.clone() else {
            return;
        };
        let (owner, repo) = match parse_repo_input(&self.local_models.hf_input) {
            Ok(parsed) => parsed,
            Err(e) => {
                self.local_models.fetch = FetchState::Failed(e.to_string());
                return;
            }
        };
        self.local_models.next_fetch += 1;
        let seq = self.local_models.next_fetch;
        self.local_models.fetch = FetchState::Loading(seq);
        let bridge = self.bridge.clone();
        self.rt.spawn_blocking(move || {
            let result = local
                .fetch_repo(&owner, &repo, hf_token().as_deref())
                .map(|variants| (owner, repo, variants))
                .map_err(|e| e.to_string());
            bridge.send(UiMsg::Local(LocalMsg::Fetched { seq, result }));
        });
    }

    /// Starts the one-click install; ignored while another is running.
    pub fn install_local(&mut self, source: InstallSource) {
        let Some(local) = self.local.clone() else {
            return;
        };
        if self.local_models.busy() {
            return;
        }
        self.local_models.error = None;
        self.local_models.next_job += 1;
        let id = self.local_models.next_job;
        let cancel = DownloadCancel::new();
        self.local_models.job = Some(Job {
            id,
            label: crate::i18n::t().agents.local_starting.into(),
            progress: None,
            cancel: cancel.clone(),
        });
        let (bridge, rt) = (self.bridge.clone(), self.rt.clone());
        self.rt.spawn_blocking(move || {
            run_install(local, source, id, cancel, bridge, rt, hf_token());
        });
    }

    /// Stops the install. The screen is free at once; the worker stops on its own.
    pub fn cancel_local_job(&mut self) {
        if let Some(job) = self.local_models.job.take() {
            job.cancel.cancel();
            self.local_models.draining = Some(job.id);
        }
    }

    /// Deletes an installed model; refused while a session uses it.
    pub fn delete_local_model(&mut self, id: String) {
        let Some(local) = self.local.clone() else {
            return;
        };
        self.local_models.confirm_delete = None;
        let bridge = self.bridge.clone();
        self.rt.spawn_blocking(move || {
            let result = local
                .store()
                .delete_model(&id, local.pool())
                .map_err(|e| e.to_string());
            bridge.send(UiMsg::Local(LocalMsg::Deleted(result)));
        });
    }

    /// What changed in the installed models: the screen's list, and whether Local is available
    /// (it appears in the provider picker with its first model and leaves with its last).
    fn local_models_changed(&mut self) {
        self.refresh_local_models();
        self.retry_preflight(ProviderId::Local);
    }

    pub fn on_local_msg(&mut self, msg: LocalMsg) {
        match msg {
            LocalMsg::Installed(list) => self.local_models.installed = list,
            LocalMsg::Hardware => {}
            LocalMsg::Fetched { seq, result } => {
                if self.local_models.fetch != FetchState::Loading(seq) {
                    return;
                }
                self.local_models.fetch = match result {
                    Ok((owner, repo, variants)) if variants.is_empty() => {
                        FetchState::Failed((crate::i18n::t().agents.local_no_gguf)(&owner, &repo))
                    }
                    Ok((owner, repo, variants)) => FetchState::Done {
                        owner,
                        repo,
                        variants,
                    },
                    Err(e) => FetchState::Failed(e),
                };
            }
            LocalMsg::Stage { job, label } => {
                if let Some(j) = self.local_models.job.as_mut().filter(|j| j.id == job) {
                    j.label = label;
                    j.progress = None;
                }
            }
            LocalMsg::Progress { job, progress } => {
                if let Some(j) = self.local_models.job.as_mut().filter(|j| j.id == job) {
                    j.progress = Some(progress);
                }
            }
            LocalMsg::Finished { job, outcome } => self.on_local_finished(job, outcome),
            LocalMsg::Deleted(result) => match result {
                Ok(()) => self.local_models_changed(),
                Err(e) => self.local_models.error = Some(e),
            },
        }
    }

    fn on_local_finished(&mut self, job: u64, outcome: Outcome) {
        let vm = &mut self.local_models;
        if vm.draining == Some(job) {
            // Cancelled and gone; it may have finished just before the cancel took hold.
            vm.draining = None;
            if matches!(outcome, Outcome::Done) {
                self.local_models_changed();
            }
            return;
        }
        if vm.job.as_ref().map(|j| j.id) != Some(job) {
            return;
        }
        vm.job = None;
        match outcome {
            Outcome::Done => self.local_models_changed(),
            Outcome::Cancelled => {}
            Outcome::Failed(message) => vm.error = Some(message),
        }
    }
}

/// The one-off request a deep widget makes to open the screen: it has no handle on the app, so
/// it leaves a flag in the egui context for the app to take.
pub fn request_open(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(request_id(), true));
    ctx.request_repaint();
}

pub fn take_request(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(request_id()))
        .unwrap_or(false)
}

fn request_id() -> egui::Id {
    egui::Id::NULL.with("open_local_models_request")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use xade_local::hf::GgufFile;
    use xade_local::store::InstalledFile;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn catalog() -> Vec<CatalogEntry> {
        Catalog::embedded().unwrap().entries
    }

    fn mac48() -> HardwareInfo {
        HardwareInfo::apple_silicon("Apple M5 Pro", 48 * GIB)
    }

    fn installed(repo: &str, quant: &str) -> InstalledModel {
        InstalledModel {
            id: format!("{repo}:{quant}"),
            name: format!("{repo} ({quant})"),
            repo: repo.into(),
            quant: quant.into(),
            files: vec![InstalledFile {
                filename: "m.gguf".into(),
                size_bytes: 1,
                sha256: None,
            }],
            total_bytes: 1,
            context_length: 32768,
            installed_at: 0,
            dir: std::path::PathBuf::new(),
        }
    }

    fn row<'a>(rows: &'a [CatalogRow], repo_part: &str) -> &'a CatalogRow {
        rows.iter().find(|r| r.repo.contains(repo_part)).unwrap()
    }

    #[test]
    fn the_catalog_is_judged_against_this_machine() {
        let rows = catalog_rows(&catalog(), &mac48(), &[]);
        assert_eq!(rows.len(), 8);
        let devstral = row(&rows, "Devstral");
        assert_eq!(
            (devstral.quant.as_str(), &devstral.fit),
            ("Q4_K_M", &FitStatus::Fits)
        );
        assert!(!devstral.installed);
        // Strongest fitting model is recommended at the top on a 48 GB Mac.
        assert!(rows[0].recommended);
        assert_eq!(rows[0].fit, FitStatus::Fits);
        let qwen4 = row(&rows, "Qwen4");
        assert_eq!(qwen4.fit, FitStatus::Fits);
        assert_eq!(qwen4.quant, "AD-IQ3_S");
        // Too big for 70% of 32 GB: still listed at the end, with its smallest build.
        let mac32 = HardwareInfo::apple_silicon("Apple M5 Pro", 32 * GIB);
        let rows32 = catalog_rows(&catalog(), &mac32, &[]);
        let qwen4_32 = row(&rows32, "Qwen4");
        assert_eq!(qwen4_32.fit, FitStatus::TooLarge);
        assert_eq!(qwen4_32.quant, "AD-IQ3_S");
    }

    #[test]
    fn a_cpu_only_machine_is_offered_the_best_build_that_runs_slowly() {
        let cpu = HardwareInfo::cpu_only("Linux x86_64", 16 * GIB);
        let rows = catalog_rows(&catalog(), &cpu, &[]);
        // On CPU-only, the smallest/fastest runnable model comes first.
        assert_eq!(rows[0].name, "Qwen3 4B");
        assert!(rows[0].recommended);
        let qwen8 = row(&rows, "Qwen3-8B");
        assert_eq!(qwen8.quant, "Q4_K_M");
        assert!(
            matches!(qwen8.fit, FitStatus::Tight { .. }),
            "{:?}",
            qwen8.fit
        );
        assert_eq!(row(&rows, "Qwen4").fit, FitStatus::TooLarge);
    }

    #[test]
    fn installed_means_that_repo_and_that_quant() {
        let have = [
            installed("unsloth/Devstral-Small-2507-GGUF", "Q4_K_M"),
            installed("unsloth/Qwen3-8B-GGUF", "Q8_0"),
        ];
        let rows = catalog_rows(&catalog(), &mac48(), &have);
        assert!(row(&rows, "Devstral").installed);
        // Another quant of the same repo is not the one on offer.
        assert!(!row(&rows, "Qwen3-8B").installed);
    }

    fn variant(id: &str, bytes: u64) -> GgufVariant {
        GgufVariant {
            id: id.into(),
            quant: xade_local::hf::bare_quant(id).into(),
            files: vec![GgufFile {
                path: format!("{id}.gguf"),
                size_bytes: bytes,
                sha256: None,
                url: String::new(),
            }],
            total_bytes: bytes,
        }
    }

    #[test]
    fn fetched_variants_are_sorted_by_size_with_the_best_fit_recommended() {
        let variants = [
            variant("Q8_0", 40 * GIB),
            variant("Q4_K_M", 9 * GIB),
            variant("Q6_K", 12 * GIB),
        ];
        let have = [installed("o/r", "Q6_K")];
        let rows = variant_rows("o", "r", &variants, &mac48(), &have);
        let ids: Vec<_> = rows.iter().map(|r| r.variant.id.as_str()).collect();
        assert_eq!(ids, ["Q4_K_M", "Q6_K", "Q8_0"]);
        assert_eq!(
            rows.iter().map(|r| r.recommended).collect::<Vec<_>>(),
            [true, false, false]
        );
        assert_eq!(
            rows.iter().map(|r| r.installed).collect::<Vec<_>>(),
            [false, true, false]
        );
        assert_eq!(rows[2].fit, FitStatus::TooLarge);
    }

    #[test]
    fn sizes_read_in_gigabytes() {
        assert_eq!(gb(16_610_544_608), "16.6 GB");
        assert_eq!(gb(0), "0.0 GB");
        assert_eq!(short_repo("unsloth/Inkling-2-Mini-GGUF"), "Inkling-2-Mini");
        assert_eq!(short_repo("o/plain"), "plain");
    }

    fn app(rt: &tokio::runtime::Runtime) -> (App, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("xade-local-models-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        crate::settings::theme::apply(&ctx);
        let app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
        (app, dir)
    }

    fn running(app: &mut App, id: u64) -> DownloadCancel {
        let cancel = DownloadCancel::new();
        app.local_models.job = Some(Job {
            id,
            label: "Downloading".into(),
            progress: None,
            cancel: cancel.clone(),
        });
        cancel
    }

    fn progress(done: u64) -> DownloadProgress {
        DownloadProgress {
            downloaded_bytes: done,
            total_bytes: 10,
            current_file: "m.gguf".into(),
            file_index: 1,
            file_count: 1,
        }
    }

    #[test]
    fn progress_and_stages_update_only_the_running_job() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (mut app, dir) = app(&rt);
        running(&mut app, 3);
        app.on_local_msg(LocalMsg::Progress {
            job: 2,
            progress: progress(9),
        });
        assert!(
            app.local_models.job.as_ref().unwrap().progress.is_none(),
            "stale job ignored"
        );
        app.on_local_msg(LocalMsg::Progress {
            job: 3,
            progress: progress(4),
        });
        assert_eq!(
            app.local_models
                .job
                .as_ref()
                .unwrap()
                .progress
                .as_ref()
                .unwrap()
                .downloaded_bytes,
            4
        );
        app.on_local_msg(LocalMsg::Stage {
            job: 3,
            label: "Installing llama-server\u{2026}".into(),
        });
        let job = app.local_models.job.as_ref().unwrap();
        assert_eq!(job.label, "Installing llama-server\u{2026}");
        assert!(job.progress.is_none(), "a new stage starts its own bar");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cancelling_frees_the_screen_at_once_and_holds_installs_until_the_worker_stops() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (mut app, dir) = app(&rt);
        let cancel = running(&mut app, 5);
        assert!(app.local_models.busy());
        app.cancel_local_job();
        assert!(cancel.is_cancelled());
        assert!(
            app.local_models.job.is_none(),
            "the bar is gone without waiting"
        );
        assert_eq!(app.local_models.draining, Some(5));
        assert!(app.local_models.busy(), "nothing new may start yet");
        // Late messages of the cancelled job change nothing.
        app.on_local_msg(LocalMsg::Progress {
            job: 5,
            progress: progress(1),
        });
        assert!(app.local_models.job.is_none());
        app.on_local_msg(LocalMsg::Finished {
            job: 5,
            outcome: Outcome::Cancelled,
        });
        assert_eq!(app.local_models.draining, None);
        assert!(!app.local_models.busy());
        assert!(app.local_models.error.is_none(), "a cancel is not an error");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_finished_job_clears_the_bar_and_a_failure_is_shown_not_swallowed() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (mut app, dir) = app(&rt);
        running(&mut app, 1);
        // Another job's result is not this one's.
        app.on_local_msg(LocalMsg::Finished {
            job: 9,
            outcome: Outcome::Failed("x".into()),
        });
        assert!(app.local_models.job.is_some() && app.local_models.error.is_none());
        app.on_local_msg(LocalMsg::Finished {
            job: 1,
            outcome: Outcome::Failed("network error: down".into()),
        });
        assert!(app.local_models.job.is_none());
        assert_eq!(
            app.local_models.error.as_deref(),
            Some("network error: down")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_second_install_is_ignored_while_one_runs() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (mut app, dir) = app(&rt);
        running(&mut app, 1);
        app.install_local(InstallSource::Catalog {
            repo: "o/r".into(),
            quant: "Q4_K_M".into(),
            kv_bytes: None,
        });
        assert_eq!(app.local_models.job.as_ref().unwrap().id, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fetch_results_of_an_older_request_are_dropped() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (mut app, dir) = app(&rt);
        app.local_models.fetch = FetchState::Loading(2);
        app.on_local_msg(LocalMsg::Fetched {
            seq: 1,
            result: Err("old".into()),
        });
        assert_eq!(app.local_models.fetch, FetchState::Loading(2));
        app.on_local_msg(LocalMsg::Fetched {
            seq: 2,
            result: Ok(("o".into(), "r".into(), vec![variant("Q4_K_M", GIB)])),
        });
        assert!(matches!(app.local_models.fetch, FetchState::Done { .. }));
        app.local_models.fetch = FetchState::Loading(3);
        app.on_local_msg(LocalMsg::Fetched {
            seq: 3,
            result: Ok(("o".into(), "r".into(), Vec::new())),
        });
        assert_eq!(
            app.local_models.fetch,
            FetchState::Failed("No GGUF models found in o/r".into())
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_refused_delete_reaches_the_error_banner() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (mut app, dir) = app(&rt);
        app.on_local_msg(LocalMsg::Deleted(Err(
            "o/r:Q4 is in use by a session".into()
        )));
        assert_eq!(
            app.local_models.error.as_deref(),
            Some("o/r:Q4 is in use by a session")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bad_repo_is_an_inline_error_and_no_request_is_made() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (mut app, dir) = app(&rt);
        let store = Arc::new(xade_local::LocalModelStore::new(dir.join("local")));
        app.local = Some(Arc::new(LocalProvider::new(store)));
        app.local_models.hf_input = "not a repo".into();
        app.fetch_local_repo();
        assert!(
            matches!(&app.local_models.fetch, FetchState::Failed(m) if m.contains("not a HuggingFace repo")),
            "{:?}",
            app.local_models.fetch
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_model_picker_asks_for_the_screen_through_the_context() {
        let ctx = egui::Context::default();
        assert!(!take_request(&ctx));
        request_open(&ctx);
        assert!(take_request(&ctx));
        assert!(!take_request(&ctx), "a request is taken once");
    }

    #[test]
    fn opening_closes_status_and_shows_the_screen() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (mut app, dir) = app(&rt);
        app.status_open = true;
        app.open_local_models_modal();
        assert!(app.local_models_open && !app.status_open);
        assert!(
            app.local_models.catalog.len() >= 6,
            "the curated list is loaded"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
