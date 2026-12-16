//! The Usage window's data: read off the UI thread when the window opens, and again while it is
//! showing. Nothing is read while it is closed.

use super::*;
use crate::windows::usage::{self, UsageVm};

/// How often an open Usage window reads its figures again.
const REFRESH: Duration = Duration::from_secs(60);

impl App {
    pub fn open_usage(&mut self) {
        self.usage.get_or_insert_with(UsageVm::default);
        self.focus(WindowKind::Usage);
        self.refresh_usage();
    }

    pub fn close_usage(&mut self) {
        self.usage = None;
        self.drop_window(WindowKind::Usage);
    }

    fn refresh_usage(&mut self) {
        let Some(vm) = self.usage.as_mut() else {
            return;
        };
        vm.gen += 1;
        vm.in_flight = true;
        let gen = vm.gen;
        let (reader, bridge) = (self.reader.clone(), self.bridge.clone());
        self.rt.spawn(async move {
            let result = reader
                .usage(usage::LOADED_DAYS)
                .await
                .map_err(|e| e.to_string());
            bridge.send(UiMsg::Usage { gen, result });
        });
    }

    /// Reads again every `REFRESH` while the window is open and showing.
    pub(super) fn poll_usage(&mut self, ctx: &egui::Context) {
        let shown = self.layout.pane_of(WindowKind::Usage).is_some_and(|id| {
            self.layout
                .pane(id)
                .is_some_and(|p| !p.collapsed && p.active_tab() == Some(WindowKind::Usage))
        });
        let Some(vm) = self.usage.as_ref().filter(|vm| shown && !vm.in_flight) else {
            return;
        };
        let left = vm
            .last_updated
            .map_or(Duration::ZERO, |at| REFRESH.saturating_sub(at.elapsed()));
        if left.is_zero() {
            self.refresh_usage();
        } else {
            ctx.request_repaint_after(left);
        }
    }

    pub(super) fn on_usage(&mut self, gen: u64, result: Result<xade_store::UsageReport, String>) {
        let Some(vm) = self.usage.as_mut().filter(|vm| vm.gen == gen) else {
            return;
        };
        vm.in_flight = false;
        vm.last_updated = Some(Instant::now());
        match result {
            Ok(report) => vm.set_report(report),
            Err(e) => {
                tracing::warn!("usage: {e}");
                vm.error = Some(e);
            }
        }
    }
}
