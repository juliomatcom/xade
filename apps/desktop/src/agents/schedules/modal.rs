//! The Schedules dialog: the tasks on the left, and the picked one's editor on the right.
//! What it lists comes from the runtime's reports; it reads and writes no file itself.

use chrono::{DateTime, Local};
use egui::RichText;
use time::OffsetDateTime;
use xade_core::{ProviderId, ScheduleId, ScheduleStatus, ScheduledTask, SessionId};
use xade_runtime::ManagerCmd;

use super::form::{self, Form, Kind, Problem};
use crate::app::App;
use crate::settings::theme;
use crate::ui::controls;
use crate::ui::icons;
use crate::windows::multi::modal::{self, Columns, MemberFields};

mod state;
#[cfg(test)]
mod tests;
mod view;

pub use state::*;
pub use view::*;
