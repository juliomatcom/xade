//! English: the source text and every other locale's fallback. Each domain's English is in its
//! own file beside this one.

use super::*;

pub const EN: Strings = Strings {
    agents: agents::EN,
    app: app::EN,
    chat: chat::EN,
    schedules: schedules::EN,
    settings: settings::EN,
    ui: ui::EN,
    usage: usage::EN,
    voice: voice::EN,
    windows: windows::EN,
    workspace: workspace::EN,
};
