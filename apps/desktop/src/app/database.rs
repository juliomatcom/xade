//! The Database window's data: statistics read off the UI thread, refreshed while it is open.

use super::*;
use crate::windows::database::DatabaseVm;

/// How often an open Database window reads the database again.
pub(super) const REFRESH: Duration = Duration::from_secs(5);

impl App {
    pub fn open_database(&mut self) {
        self.database.get_or_insert_with(DatabaseVm::default);
        self.focus(WindowKind::Database);
        self.refresh_database();
    }

    pub fn close_database(&mut self) {
        self.database = None;
        self.drop_window(WindowKind::Database);
    }

    /// Reads the statistics now; an older read still in flight is dropped when it lands.
    pub fn refresh_database(&mut self) {
        let Some(vm) = self.database.as_mut() else {
            return;
        };
        vm.gen += 1;
        vm.in_flight = true;
        let gen = vm.gen;
        let (reader, bridge) = (self.reader.clone(), self.bridge.clone());
        self.rt.spawn(async move {
            let result = reader.db_stats().await.map_err(|e| e.to_string());
            bridge.send(UiMsg::DbStats { gen, result });
        });
    }

    /// Reads again every `REFRESH` while the window is open and showing.
    pub(super) fn poll_database(&mut self, ctx: &egui::Context) {
        let shown = self.layout.pane_of(WindowKind::Database).is_some_and(|id| {
            self.layout
                .pane(id)
                .is_some_and(|p| !p.collapsed && p.active_tab() == Some(WindowKind::Database))
        });
        let Some(vm) = self.database.as_ref().filter(|_| shown) else {
            return;
        };
        if vm.in_flight {
            return;
        }
        let left = vm
            .last_updated
            .map_or(Duration::ZERO, |at| REFRESH.saturating_sub(at.elapsed()));
        if left.is_zero() {
            self.refresh_database();
        } else {
            ctx.request_repaint_after(left);
        }
    }

    pub(super) fn on_db_stats(&mut self, gen: u64, result: Result<xade_store::DbStats, String>) {
        let Some(vm) = self.database.as_mut().filter(|vm| vm.gen == gen) else {
            return;
        };
        vm.in_flight = false;
        vm.last_updated = Some(Instant::now());
        match result {
            Ok(stats) => {
                vm.stats = Some(stats);
                vm.error = None;
            }
            Err(e) => {
                tracing::warn!("database stats: {e}");
                vm.error = Some(e);
            }
        }
    }
}
