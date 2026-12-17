//! The words of home, session, multi-session and guide windows (`windows/`), with their English.

/// One field per text: `&'static str` when fixed, `fn` when built from values.
pub struct Strings {
    /// Window header: expand a collapsed window.
    pub win_expand: &'static str,
    /// Window header: collapse a window to its header.
    pub win_collapse: &'static str,
    /// Window header: restore a maximized window.
    pub win_restore: &'static str,
    /// Window header: maximize a window.
    pub win_maximize: &'static str,
    /// Tab bar: close every tab of a window.
    pub win_close: &'static str,
    /// Tab menu: move the tab into a window of its own.
    pub tab_move_new_window: &'static str,
    /// Tab menu: move the tab into a new window to the right.
    pub tab_split_right: &'static str,
    /// Tab menu: move the tab into a new window below.
    pub tab_split_down: &'static str,
    /// Tab menu: close this tab.
    pub tab_close: &'static str,
    /// Tab menu: close every other tab of the window.
    pub tab_close_others: &'static str,
    /// Dragging a tab away from every window: it becomes a window of its own.
    pub tab_drop_new_window: &'static str,
    /// Context menu: open a session or file as a tab.
    pub open_here: &'static str,
    /// Context menu: open a session or file in a window of its own.
    pub open_in_new_window: &'static str,
    /// App menu: start a session in a window of its own.
    pub menu_new_session_window: &'static str,
    /// Name used for a provider that is not installed.
    pub session_agent_fallback: &'static str,
    /// Header title of a session with no title yet.
    pub session_untitled: &'static str,
    /// Close tooltip of a session window.
    pub session_close: &'static str,
    /// Tooltip of the session title, which a click renames.
    pub session_rename_tip: &'static str,
    /// Shown while a fork is being prepared.
    pub session_fork_preparing: &'static str,
    /// Why a session cannot fork: no messages yet.
    pub session_fork_empty: &'static str,
    /// Why a session cannot fork: it is busy.
    pub session_fork_busy: &'static str,
    /// Why a session cannot fork: no target provider.
    pub session_fork_no_provider: &'static str,
    /// Fork menu entry for a provider.
    pub session_fork_to: fn(&str) -> String,
    /// Tooltip of the fork button.
    pub session_fork_tip: &'static str,
    /// Tooltip of the header's review button.
    pub session_review_tip: &'static str,
    /// Why the review button is off: no provider to review with.
    pub session_review_no_provider: &'static str,
    /// Tip of the disabled Review button while this session has changed no file.
    pub session_review_no_changes: &'static str,
    /// Review menu entry for a provider.
    pub session_review_to: fn(&str) -> String,
    /// Shown while a provider reviews the changes.
    pub session_review_running: fn(&str) -> String,
    /// Accessible name of the header's review button, and the header menu's submenu.
    pub menu_review_changes: &'static str,
    /// Why a session cannot become a multi-session: it is busy.
    pub session_multi_busy: &'static str,
    /// Why a session cannot become a multi-session: no provider.
    pub session_multi_no_provider: &'static str,
    /// Tooltip of the add-models button.
    pub session_multi_tip: &'static str,
    /// Warning strip: the session is open in another process (without the warning icon).
    pub session_open_elsewhere: fn(&str) -> String,
    /// Strip text: the transcript changed in another process.
    pub session_updated_elsewhere: &'static str,
    /// Button reloading the transcript.
    pub session_reload: &'static str,
    /// Status dot tooltip: idle.
    pub session_status_idle: &'static str,
    /// Status dot tooltip: streaming.
    pub session_status_streaming: &'static str,
    /// Status dot tooltip: needs approval.
    pub session_status_needs_approval: &'static str,
    /// Status dot tooltip: error with its summary.
    pub session_status_error: fn(&str) -> String,
    /// Status dot tooltip: starting.
    pub session_status_starting: &'static str,
    /// Status dot tooltip: closed.
    pub session_status_closed: &'static str,
    /// Permission banner heading for a tool.
    pub session_allow_tool: fn(&str) -> String,
    /// Permission banner: open the diff review.
    pub session_review_changes: &'static str,
    /// Permission banner: approve.
    pub session_approve: &'static str,
    /// Permission banner: approve and enable auto mode.
    pub session_approve_auto: &'static str,
    /// Permission banner: deny.
    pub session_deny: &'static str,
    /// Title of the subagent window.
    pub session_subagent_title: &'static str,
    /// Note at the top of the subagent window.
    pub session_subagent_note: &'static str,
    /// Tooltip of the frames-per-second counter.
    pub bar_fps_tip: &'static str,
    /// Update pill text, without the link icon.
    pub bar_update_available: fn(&str) -> String,
    /// Update pill once installed: restart to run the new version (version).
    pub bar_update_restart: fn(&str) -> String,
    /// Update pill tooltip (version).
    pub bar_update_tip: fn(&str) -> String,
    /// Tooltip of the providers section.
    pub bar_provider_status: &'static str,
    /// Status bar: no active directory.
    pub bar_no_directory: &'static str,
    /// Status bar: the directory is not a git repository.
    pub bar_not_a_repo: &'static str,
    /// Status bar: git is not installed.
    pub bar_git_missing: &'static str,
    /// Tooltip when git is missing, with the download URL.
    pub bar_git_missing_tip: fn(&str) -> String,
    /// Detached HEAD description.
    pub bar_git_detached: fn(&str) -> String,
    /// Branch name when unknown.
    pub bar_git_unknown: &'static str,
    /// Git head label in the status bar.
    pub bar_git_head: fn(&str) -> String,
    /// Count suffix: staged files.
    pub bar_git_staged: &'static str,
    /// Count suffix: modified files.
    pub bar_git_modified: &'static str,
    /// Count suffix: untracked files.
    pub bar_git_untracked: &'static str,
    /// Status bar: no local changes.
    pub bar_git_clean: &'static str,
    /// Tooltip of the git section.
    pub bar_review_changes: &'static str,
    /// Top-left menu item that opens the Git window.
    pub menu_git: &'static str,
    /// Close tooltip of the Git window.
    pub gw_close: &'static str,
    /// Header badge of the Git window.
    pub gw_badge: &'static str,
    /// Header title of the Git window.
    pub gw_title: &'static str,
    /// Header summary: repositories, those with changes, and changed files.
    pub gw_summary: fn(usize, usize, usize) -> String,
    /// Shown while the Git window looks for repositories.
    pub gw_scanning: &'static str,
    /// Shown when the scan hit its limit.
    pub gw_partial: &'static str,
    /// Tooltip of the partial-scan note.
    pub gw_partial_tip: &'static str,
    /// Refresh button of the Git window.
    pub gw_refresh: &'static str,
    /// No repository found in the scanned workspace.
    pub gw_empty: &'static str,
    /// Hint on a workspace that has not been scanned.
    pub gw_not_scanned: &'static str,
    /// A repository whose status has not arrived yet.
    pub gw_loading: &'static str,
    /// A repository without changes.
    pub gw_clean: &'static str,
    /// Badge of a repository inside another.
    pub gw_kind_nested: &'static str,
    /// Badge of a submodule.
    pub gw_kind_submodule: &'static str,
    /// Badge of a linked worktree.
    pub gw_kind_worktree: &'static str,
    /// Badge of a repository reached through a symlink.
    pub gw_kind_symlink: &'static str,
    /// Badge of the repository around a workspace that is no repository itself.
    pub gw_kind_containing: &'static str,
    /// Note on a symlink that leaves the workspace.
    pub gw_external_link: &'static str,
    /// Note after a truncated list of changed files.
    pub gw_more_files: &'static str,
    /// Close tooltip of the Get started window.
    pub guide_close: &'static str,
    /// Header badge of the Get started window.
    pub guide_badge: &'static str,
    /// Header title of the Get started window.
    pub guide_title: &'static str,
    /// Button of the Local AI card.
    pub guide_setup_local: &'static str,
    /// Heading of the Get started body.
    pub guide_welcome: &'static str,
    /// Intro sentence of the Get started body.
    pub guide_intro: &'static str,
    /// Line listing the ready providers, without the check icon.
    pub guide_ready: fn(&str) -> String,
    /// Button opening a project folder.
    pub guide_open_folder: &'static str,
    /// Button rechecking the providers.
    pub guide_check_again: &'static str,
    /// Hint when an installed CLI is not found.
    pub guide_path_hint: &'static str,
    /// Provider state: still checking.
    pub guide_checking: &'static str,
    /// Provider state: ready.
    pub guide_ready_state: &'static str,
    /// Provider state: not set up.
    pub guide_not_set_up: &'static str,
    /// Provider state: not installed.
    pub guide_not_installed: &'static str,
    /// Provider state: not signed in.
    pub guide_not_signed_in: &'static str,
    /// Provider state: failing.
    pub guide_not_working: &'static str,
    /// Link to a provider's docs.
    pub guide_docs: &'static str,
    /// Step name: install command.
    pub guide_step_install: &'static str,
    /// Step name: sign-in command.
    pub guide_step_sign_in: &'static str,
    /// Tooltip of a command's copy button.
    pub guide_copy: &'static str,
    /// Quota glyph label for providers with a web dashboard.
    pub quota_web: &'static str,
    /// Quota tooltip: the CLI does not report usage.
    pub quota_not_reported: &'static str,
    /// Quota tooltip: open the dashboard host (without the link icon).
    pub quota_open_url: fn(&str) -> String,
    /// Quota tooltip: nothing reported yet.
    pub quota_no_data_yet: &'static str,
    /// Quota window name: the 5 hour session.
    pub quota_five_hour: &'static str,
    /// Quota window name: the weekly window.
    pub quota_weekly: &'static str,
    /// Quota tooltip line: a window's percentage used.
    pub quota_used: fn(&str, f32) -> String,
    /// Quota tooltip line: a window with no data.
    pub quota_no_data: fn(&str) -> String,
    /// Time until a quota window resets.
    pub quota_resets_in: fn(&str) -> String,
    /// Top bar toggle: Sessions.
    pub top_home: &'static str,
    /// Top bar toggle: Workspace.
    pub top_workspace: &'static str,
    /// Tooltip of the Sessions / Workspace toggle with its shortcut.
    pub top_toggle_tip: fn(&str) -> String,
    /// Hint of the session search field.
    pub top_search_hint: &'static str,
    /// Tooltip of the session search field with its shortcut.
    pub top_search_tip: fn(&str) -> String,
    /// Tooltip of the keyboard shortcuts button.
    pub top_shortcuts_tip: fn(&str) -> String,
    /// Button re-tiling the windows.
    pub top_tile: &'static str,
    /// Tooltip of the tile button with its shortcut.
    pub top_tile_tip: fn(&str) -> String,
    /// Tooltip of the settings gear with its shortcut.
    pub top_settings_tip: fn(&str) -> String,
    /// Menu item restoring the default settings.
    pub top_restore_settings: &'static str,
    /// Tooltip of the restore item.
    pub top_restore_settings_tip: &'static str,
    /// Scope dropdown: every workspace.
    pub top_all_workspaces: &'static str,
    /// Tooltip of the open-session button with its shortcut.
    pub top_open_session_tip: fn(&str) -> String,
    /// Primary button starting a session.
    pub top_new_session: &'static str,
    pub top_session: &'static str,
    /// Why New Session is disabled: no workspace selected.
    pub top_select_workspace: &'static str,
    /// Tooltip of the new-session button with its shortcut.
    pub top_new_session_tip: fn(&str) -> String,
    pub top_new_terminal: &'static str,
    pub top_new_terminal_tip: fn(&str) -> String,
    /// Why New Session is disabled: no provider.
    pub top_no_provider: &'static str,
    /// Button starting a multi-session.
    pub top_multi: &'static str,
    /// Tooltip of the multi button with its shortcut.
    pub top_new_multi_tip: fn(&str) -> String,
    /// Heading of the workspace list.
    pub sidebar_workspaces: &'static str,
    /// Tooltip of the arrow hiding the sidebar.
    pub sidebar_hide: &'static str,
    /// Tooltip of the arrow showing the sidebar.
    pub sidebar_show: &'static str,
    /// Workspace context menu: reveal in the file manager.
    pub sidebar_view_in_explorer: &'static str,
    /// Workspace context menu: open git changes.
    pub sidebar_git_changes: &'static str,
    /// Workspace context menu and Memory submenu title.
    pub sidebar_memory: &'static str,
    /// Workspace context menu: close the workspace.
    pub sidebar_close_workspace: &'static str,
    /// Tooltip of the collapse-tree button with its shortcut.
    pub sidebar_collapse_tree_tip: fn(&str) -> String,
    /// Accessible label of the collapse-tree button.
    pub sidebar_collapse_tree: &'static str,
    /// Refresh button label while it runs.
    pub sidebar_refreshing: &'static str,
    /// Refresh button label.
    pub sidebar_refresh: &'static str,
    /// Tooltip of the refresh button.
    pub sidebar_refresh_tip: &'static str,
    /// App menu: add a directory.
    pub menu_add_directory: &'static str,
    /// App menu: Sessions submenu.
    pub menu_sessions: &'static str,
    /// Sessions submenu: new session.
    pub menu_new_session: &'static str,
    /// Sessions submenu: new multi-session.
    pub menu_new_multi_session: &'static str,
    pub menu_new_terminal: &'static str,
    /// Sessions submenu: open a session.
    pub menu_open_session: &'static str,
    /// Sessions submenu: search sessions.
    pub menu_search_sessions: &'static str,
    /// Sessions submenu: refresh sessions.
    pub menu_refresh_sessions: &'static str,
    /// Sessions submenu: stop the turn.
    pub menu_stop_turn: &'static str,
    /// Sessions submenu: toggle auto mode.
    pub menu_toggle_auto: &'static str,
    /// Sessions submenu: start or stop voice input.
    pub menu_toggle_voice: &'static str,
    /// Sessions menu: fork the focused session.
    pub menu_fork_session: &'static str,
    /// Sessions menu: continue the focused session as a multi-session.
    pub menu_promote_multi: &'static str,
    /// App menu: Files submenu.
    pub menu_files: &'static str,
    /// Files submenu: new file.
    pub menu_new_file: &'static str,
    /// Files submenu: open a file.
    pub menu_open_file: &'static str,
    /// Files submenu: quick open by name.
    pub menu_open_file_by_name: &'static str,
    /// Files submenu: reveal in the sidebar.
    pub menu_reveal_in_sidebar: &'static str,
    /// Files submenu: collapse the file tree.
    pub menu_collapse_file_tree: &'static str,
    /// Files submenu: save.
    pub menu_save: &'static str,
    /// Files submenu: save as.
    pub menu_save_as: &'static str,
    /// App menu: View submenu.
    pub menu_view: &'static str,
    /// View submenu: toggle Home / Workspace.
    pub menu_home_workspace: &'static str,
    /// View submenu: toggle the sidebar.
    pub menu_toggle_sidebar: &'static str,
    /// View submenu: find in window.
    pub menu_find_in_window: &'static str,
    /// View submenu: git changes.
    pub menu_git_changes: &'static str,
    /// View submenu: re-tile windows.
    pub menu_retile: &'static str,
    /// View submenu: maximize or restore.
    pub menu_maximize_restore: &'static str,
    /// View submenu: next window.
    pub menu_next_window: &'static str,
    /// View submenu: previous window.
    pub menu_prev_window: &'static str,
    /// View submenu: close window.
    pub menu_close_window: &'static str,
    /// Memory submenu: global memory.
    pub menu_global_memory: &'static str,
    /// Memory submenu: workspace memory.
    pub menu_workspace_memory: &'static str,
    /// Why workspace memory is disabled.
    pub menu_workspace_memory_tip: &'static str,
    /// Memory submenu: team memory.
    pub menu_team_memory: &'static str,
    /// Why team memory is disabled.
    pub menu_team_memory_tip: &'static str,
    /// App menu: open the teams window.
    pub menu_teams: &'static str,
    /// App menu: open Local models.
    pub menu_local_models: &'static str,
    /// Tooltip of the Local models item.
    pub menu_local_models_tip: &'static str,
    /// App menu: Theme submenu.
    pub menu_theme: &'static str,
    /// App menu: open settings.
    pub menu_settings: &'static str,
    /// App menu: restore the default settings.
    pub menu_restore_settings: &'static str,
    /// App menu: export a backup.
    pub menu_export_backup: &'static str,
    /// Tooltip of the export item.
    pub menu_export_backup_tip: &'static str,
    /// App menu: import a backup.
    pub menu_import_backup: &'static str,
    /// Tooltip of the import item.
    pub menu_import_backup_tip: &'static str,
    /// App menu: keyboard shortcuts.
    pub menu_shortcuts: &'static str,
    /// App menu: status window.
    pub menu_status: &'static str,
    /// Opens the Voice input dialog.
    pub menu_voice: &'static str,
    /// App menu entry opening the Database window.
    pub menu_database: &'static str,
    /// App menu: setup guide.
    pub menu_setup_guide: &'static str,
    /// App menu: help.
    pub menu_help: &'static str,
    /// App menu: what's new.
    pub menu_whats_new: &'static str,
    /// App menu: about.
    pub menu_about: &'static str,
    /// Menu item: the Support dialog.
    pub menu_support: &'static str,
    /// Menu item: the Remote Relay modal.
    pub menu_remote_relay: &'static str,
    /// Tooltip of the Remote Relay button and menu item.
    pub top_remote_relay_tip: &'static str,
    /// Remote Relay modal title.
    pub remote_title: &'static str,
    /// Idle state.
    pub remote_idle_note: &'static str,
    /// The four steps shown before sharing starts.
    pub remote_how: [&'static str; 4],
    /// Start button.
    pub remote_start: &'static str,
    /// Shown while the pairing code is made.
    pub remote_starting: &'static str,
    /// Under the QR code.
    pub remote_scan: &'static str,
    /// Countdown, seconds left.
    pub remote_expires: fn(u64) -> String,
    pub remote_paste_expires: fn(u64) -> String,
    /// Regenerate button.
    pub remote_regenerate: &'static str,
    /// In place of the QR code while a new one is made.
    pub remote_regenerating: &'static str,
    /// Manual answer field label.
    pub remote_manual_label: &'static str,
    /// Manual answer button.
    pub remote_manual_pair: &'static str,
    /// Bad pasted answer.
    pub remote_manual_invalid: &'static str,
    /// Stop sharing.
    pub remote_stop: &'static str,
    /// Allow prompt title.
    pub remote_confirm_title: &'static str,
    /// Allow prompt note.
    pub remote_confirm_note: &'static str,
    /// Allow button.
    pub remote_allow: &'static str,
    /// Reject button.
    pub remote_reject: &'static str,
    /// Connected state.
    pub remote_connected: &'static str,
    /// Signal quality labels for the Connected modal.
    pub remote_signal_measuring: &'static str,
    pub remote_signal_excellent: &'static str,
    pub remote_signal_good: &'static str,
    pub remote_signal_fair: &'static str,
    pub remote_signal_slow: &'static str,
    /// Metric card titles and labels in the Connected modal.
    pub remote_metric_network: &'static str,
    /// Network cards: this computer's address and port, and the phone's.
    /// Modal footer beside the shield icon: how the phone link is protected.
    pub remote_encrypted: &'static str,
    pub remote_metric_computer: &'static str,
    pub remote_metric_phone: &'static str,
    /// After the port, when it is fixed in settings.json (`remote.udp_port`).
    pub remote_net_fixed: &'static str,
    /// The public `ip:port` the phone dials from outside.
    pub remote_net_public: fn(&str) -> String,
    /// The router forwards the port; the argument is "UPnP" or "NAT-PMP".
    pub remote_net_forwarded: fn(&str) -> String,
    pub remote_net_not_forwarded: &'static str,
    /// No public address was found (offline from the internet, or local network only).
    pub remote_net_no_public: &'static str,
    pub remote_path_lan: &'static str,
    pub remote_path_wan: &'static str,
    pub remote_path_p2p: &'static str,
    pub remote_no_relay: &'static str,
    pub remote_verified_code: fn(&str) -> String,
    pub remote_metric_traffic: &'static str,
    pub remote_traffic_sub: fn(&str) -> String,
    pub remote_traffic_idle: &'static str,
    pub remote_metric_uptime: &'static str,
    pub remote_reconnects: fn(u32) -> String,
    pub remote_metric_sessions: &'static str,
    pub remote_live_sync: &'static str,
    /// Phone link dropped while sharing stays active for reconnect.
    pub remote_reconnecting: &'static str,
    /// Reconnecting note.
    pub remote_reconnecting_note: &'static str,
    pub remote_troubleshoot: &'static str,
    /// How many open sessions the phone can see.
    pub remote_sessions_shared: fn(usize) -> String,
    /// Connected note.
    pub remote_awake_note: &'static str,
    /// Disconnect button.
    pub remote_disconnect: &'static str,
    /// Expired state.
    pub remote_expired: &'static str,
    /// Failure title.
    pub remote_failed: &'static str,
    /// Retry button.
    pub remote_try_again: &'static str,
    /// A phone answered and the secure link is being set up.
    pub remote_connecting: &'static str,
    pub remote_connecting_note: &'static str,
    /// Connecting checklist: the answer is in, the phone is reachable, the link is secured.
    pub remote_step_answer: &'static str,
    pub remote_step_reach: &'static str,
    pub remote_step_secure: &'static str,
    /// Seconds elapsed and seconds left before the attempt gives up.
    pub remote_connecting_time: fn(u64, u64) -> String,
    /// No local network address was found.
    pub remote_no_lan: &'static str,
    /// The phone answered but could not be reached.
    pub remote_unreachable: &'static str,
    /// The phone left after pairing.
    pub remote_phone_disconnected: &'static str,
    /// App menu: exit.
    pub menu_exit: &'static str,
    /// Tooltip of the menu button.
    pub menu_tip: &'static str,
    /// Origin filter: every origin.
    pub sidebar_origin_all: &'static str,
    /// Banner when no coding agent CLI is installed.
    pub home_no_cli: &'static str,
    /// Button rechecking the providers.
    pub home_retry: &'static str,
    /// Button opening the setup guide.
    pub home_setup_guide: &'static str,
    /// Pager: previous page.
    pub home_prev: &'static str,
    /// Pager: next page.
    pub home_next: &'static str,
    /// Pager label with the current page and the page count.
    pub home_page_of: fn(u64, u64) -> String,
    /// Empty state: the search matched nothing.
    pub home_empty_search: &'static str,
    /// Empty state: no directory added.
    pub home_empty_no_directory: &'static str,
    /// Empty state: a workspace without sessions.
    pub home_empty_no_sessions: &'static str,
    /// Card title of an untitled multi-session.
    pub home_new_multi_session: &'static str,
    /// Card trash tooltip while the session runs elsewhere.
    pub home_running_in: fn(&str) -> String,
    /// Tooltip of a card's delete button.
    pub home_delete_forever: &'static str,
    /// Card status: closed.
    pub home_status_closed: &'static str,
    /// Card status: starting.
    pub home_status_starting: &'static str,
    /// Card status: idle.
    pub home_status_idle: &'static str,
    /// Card status: streaming.
    pub home_status_streaming: &'static str,
    /// Card status: needs approval.
    pub home_status_needs_approval: &'static str,
    /// Card status: error.
    pub home_status_error: &'static str,
    /// Relative time: under a minute ago.
    pub home_just_now: &'static str,
    /// Relative time in minutes.
    pub home_minutes_ago: fn(i64) -> String,
    /// Relative time in hours.
    pub home_hours_ago: fn(i64) -> String,
    /// Relative time in days.
    pub home_days_ago: fn(i64) -> String,
    /// Thinking effort: default.
    pub effort_default: &'static str,
    /// Thinking effort: low.
    pub effort_low: &'static str,
    /// Thinking effort: medium.
    pub effort_medium: &'static str,
    /// Thinking effort: high.
    pub effort_high: &'static str,
    /// Thinking effort: extra high.
    pub effort_xhigh: &'static str,
    /// Thinking effort: max.
    pub effort_max: &'static str,
    /// Auto mode toggle, on.
    pub auto_on: &'static str,
    /// Auto mode toggle, off.
    pub auto_off: &'static str,
    /// Button cancelling a dialog.
    pub win_cancel: &'static str,
    /// Remove-model button label and tooltip.
    pub mm_remove_model: &'static str,
    /// Tooltip of the auto-approve toggle of a member.
    pub mm_auto_tip: &'static str,
    /// Team picker entry for a team that is not saved.
    pub mm_one_off: &'static str,
    /// Dialog title when continuing a session as a multi-session.
    pub mm_title_continue: &'static str,
    /// Dialog title for a new multi-session.
    pub mm_title_new: &'static str,
    /// Dialog subtitle when continuing a session.
    pub mm_subtitle_promote: fn(&str) -> String,
    /// Dialog subtitle for a new multi-session.
    pub mm_subtitle_new: fn(&str) -> String,
    /// Label of the team picker.
    pub mm_team_label: &'static str,
    /// Button opening the teams window.
    pub mm_manage: &'static str,
    /// Tooltip of the manage button.
    pub mm_manage_tip: &'static str,
    /// Label of the title field.
    pub mm_title_label: &'static str,
    /// Hint of the title field.
    pub mm_title_hint: &'static str,
    /// Heading of the member list.
    pub mm_members: &'static str,
    /// Column header: handle.
    pub mm_col_handle: &'static str,
    pub mm_handle_tip: &'static str,
    /// Column header: provider.
    pub mm_col_provider: &'static str,
    /// Column header: model.
    pub mm_col_model: &'static str,
    /// Column header: thinking effort.
    pub mm_col_thinking: &'static str,
    /// Column header: auto mode.
    pub mm_col_auto: &'static str,
    /// Warning under a member that cannot run here.
    pub mm_unavailable: &'static str,
    /// Button adding a member.
    pub mm_add_model: &'static str,
    /// Label of the save-as-team field.
    pub mm_save_as_team: &'static str,
    /// Hint of the save-as-team field.
    pub mm_save_as_hint: &'static str,
    /// Button updating the saved team.
    pub mm_update_team: &'static str,
    /// Tooltip of the update-team button.
    pub mm_update_team_tip: &'static str,
    /// Button starting the multi-session.
    pub mm_start: &'static str,
    /// Banner: broadcasts paused after some hops (without the warning icon).
    pub multi_paused: fn(u32) -> String,
    /// Button resuming paused broadcasts.
    pub multi_resume: &'static str,
    /// Strip text before the members awaiting approval (without the warning icon).
    pub multi_awaiting: &'static str,
    /// Button jumping to a member awaiting approval.
    pub multi_review: fn(&str) -> String,
    /// Close tooltip of a multi-session window.
    pub multi_close: &'static str,
    /// Team menu: edit the team.
    pub multi_edit_team: &'static str,
    /// Tooltip of the edit-team item.
    pub multi_edit_team_tip: &'static str,
    /// Team menu: update the team.
    pub multi_update_team: &'static str,
    /// Tooltip of the update-team item.
    pub multi_update_team_tip: &'static str,
    /// Team menu: copy as a new team.
    pub multi_copy_team: &'static str,
    /// Tooltip of the copy-team item.
    pub multi_copy_team_tip: &'static str,
    /// Tooltip and accessible label of the save-team button.
    pub multi_save_team: &'static str,
    /// Hint of the team name field.
    pub multi_team_name_hint: &'static str,
    /// Tab of the team feed.
    pub multi_tab_team: &'static str,
    /// Note next to a member's model.
    pub multi_locked: &'static str,
    /// Tooltip of a member's effort picker.
    pub multi_thinking_tip: &'static str,
    /// Button stopping one member.
    pub multi_stop: &'static str,
    /// Greeting under the member row of an empty Team feed.
    pub multi_team_ready: &'static str,
    /// Greeting of an empty single chat (the CLI's name).
    pub welcome_single: fn(&str) -> String,
    /// Label of a member that is answering.
    pub multi_responding: &'static str,
    /// Live status of a member that is thinking.
    pub multi_thinking_tokens: fn(u64) -> String,
    /// Feed label of a message sent to everyone.
    pub multi_to_all: &'static str,
    /// Feed label of a message sent to one member.
    pub multi_to_handle: fn(&str) -> String,
    /// Feed label of a member's broadcast.
    pub multi_to_team: fn(&str) -> String,
    /// Feed label of a member's broadcast to specific teammates (sender, `#a, #b`).
    pub multi_to_members: fn(&str, &str) -> String,
    /// Badge of a broadcast between models.
    pub multi_model_to_model: &'static str,
    /// Composer hint while the target is busy.
    pub multi_hint_busy: fn(&str) -> String,
    /// Composer hint with the send key.
    pub multi_hint_send: fn(&str) -> String,
    /// Label of the button stopping every member, after its stop square.
    pub multi_stop_all: &'static str,
    /// Tooltip and accessible name of the stop-all button.
    pub multi_stop_all_tip: &'static str,
    /// Why Send is disabled: the target is not running.
    pub multi_target_not_running: &'static str,
    /// Why Send is disabled: nothing typed.
    pub multi_type_message: &'static str,
    /// Send tooltip in queue mode.
    pub multi_queue_tip: fn(&str) -> String,
    /// Send tooltip in steer mode.
    pub multi_steer_tip: fn(&str) -> String,
    /// Label of the target pills.
    pub multi_to: &'static str,
    /// Target pill: every model.
    pub multi_all: &'static str,
    /// Button sending into the running turn.
    pub multi_steer: &'static str,
    /// Button queueing until the turn ends.
    pub multi_queue: &'static str,
    /// Tooltip of the steer button.
    pub multi_steer_now_tip: fn(&str) -> String,
    /// Tooltip of the queue button.
    pub multi_queue_later_tip: fn(&str) -> String,
    /// Close tooltip of the Database window.
    pub db_close: &'static str,
    /// Header badge of the Database window.
    pub db_badge: &'static str,
    /// Header title of the Database window.
    pub db_title: &'static str,
    /// Refresh button of the Database window.
    pub db_refresh: &'static str,
    /// Overview tab of the Database window.
    pub db_tab_overview: &'static str,
    /// Schema tab of the Database window.
    pub db_tab_schema: &'static str,
    /// Metric card: size of the database file.
    pub db_card_disk: &'static str,
    /// Metric card: write-ahead log and shared-memory file sizes.
    pub db_card_wal: &'static str,
    /// Metric card: free (reusable) pages.
    pub db_card_free: &'static str,
    /// Metric card: schema version and journal mode.
    pub db_card_schema: &'static str,
    /// Overview column: table name.
    pub db_col_table: &'static str,
    /// Overview column: row count.
    pub db_col_rows: &'static str,
    /// Overview column: column count.
    pub db_col_cols: &'static str,
    /// Overview column: index count.
    pub db_col_indexes: &'static str,
    /// Badge of a full-text search (virtual) table.
    pub db_fts_badge: &'static str,
    /// Schema card tag: primary key column.
    pub db_pk: &'static str,
    /// Schema card tag: foreign key column.
    pub db_fk: &'static str,
    /// Shown while the first read is pending.
    pub db_loading: &'static str,
    /// Shown when the database could not be read, with the reason.
    pub db_error: fn(&str) -> String,
    /// Schema card header and Overview caption: a row count.
    pub db_rows_n: fn(u64) -> String,
    /// Metric card: SQLite engine version.
    pub db_card_sqlite: &'static str,
    /// Metric card: open database connections.
    pub db_card_connections: &'static str,
    /// Metric card: pages in the database file.
    pub db_card_pages: &'static str,
    /// Metric card: rows across all tables.
    pub db_card_objects: &'static str,
    /// Connections sublabel: one writer thread and one reader.
    pub db_sub_connections: &'static str,
    /// Connections sublabel when the writer thread has stopped.
    pub db_sub_writer_stopped: &'static str,
    /// SQLite card sublabel: the busy timeout in milliseconds.
    pub db_sub_timeout: fn(u64) -> String,
    /// Pages card sublabel: page size and cache size, already formatted.
    pub db_sub_pages: fn(&str, &str) -> String,
    /// Objects card sublabel: table and trigger counts.
    pub db_sub_objects: fn(usize, usize) -> String,
    /// Blast Radius source picker: compare the working tree with HEAD.
    pub blast_source_tree: &'static str,
    /// Blast Radius source picker: compare two branches or refs.
    pub blast_source_refs: &'static str,
    /// Blast Radius source picker: compare a GitHub pull request.
    pub blast_source_pr: &'static str,
    /// Blast Radius: run the analysis.
    pub blast_analyze: &'static str,
    /// Blast Radius: the branch the change is compared against.
    pub blast_base: &'static str,
    /// Blast Radius: the branch holding the change.
    pub blast_head: &'static str,
    /// Blast Radius: branch picker with nothing chosen.
    pub blast_pick_ref: &'static str,
    /// Blast Radius: filter hint inside the branch search popup.
    pub blast_search_ref: &'static str,
    /// Blast Radius: empty state when no branch matches the filter.
    pub blast_no_ref_match: &'static str,
    /// Blast Radius: reload the branch list.
    pub blast_refresh_branches: &'static str,
    /// Blast Radius: hint of the pull request field.
    pub blast_pr_hint: &'static str,
    /// Blast Radius: tooltip of the pull request field.
    pub blast_pr_note: &'static str,
    /// Blast Radius: hide the Tests column.
    pub blast_hide_tests: &'static str,
    /// Blast Radius: hint of the search field.
    pub blast_search_hint: &'static str,
    /// Blast Radius: fit the schematic to the view.
    pub blast_fit: &'static str,
    /// Blast Radius: tooltip of Fit.
    pub blast_fit_tip: &'static str,
    /// Blast Radius: tooltip of the zoom-in button.
    pub blast_zoom_in: &'static str,
    /// Blast Radius: tooltip of the zoom-out button.
    pub blast_zoom_out: &'static str,
    /// Blast Radius: tooltip of the zoom percentage button.
    pub blast_zoom_reset: &'static str,
    /// Verdict strip: count of changed symbols.
    pub blast_v_modified: fn(usize) -> String,
    /// Verdict strip: count of changed signatures.
    pub blast_v_signature: fn(usize) -> String,
    /// Verdict strip: deleted symbols and the references still using them.
    pub blast_v_deleted: fn(usize, usize) -> String,
    /// Verdict strip: referencing symbols and their files.
    pub blast_v_refs: fn(usize, usize) -> String,
    /// Verdict strip: changed symbols no test reaches.
    pub blast_v_untested: fn(usize) -> String,
    /// Verdict strip: lock, binary and generated files left out.
    pub blast_v_noise: fn(usize) -> String,
    /// Verdict strip: tooltip of a count.
    pub blast_v_filter_tip: &'static str,
    /// Plate tag: the signature changed.
    pub blast_tag_sig: &'static str,
    /// Plate tag: the symbol was deleted.
    pub blast_tag_del: &'static str,
    /// Plate tag: the symbol is new.
    pub blast_tag_add: &'static str,
    /// Reference tag: matched through an import, a path or a receiver.
    pub blast_conf_import: &'static str,
    /// Reference tag: matched by name only.
    pub blast_conf_name: &'static str,
    /// Reference tag: a comment or string.
    pub blast_conf_low: &'static str,
    /// Folded file plate: how many changed symbols it holds.
    pub blast_group_symbols: fn(usize) -> String,
    /// Inspector tag of a changed signature.
    pub blast_kind_signature: &'static str,
    /// Inspector tag of a deleted symbol.
    pub blast_kind_deleted: &'static str,
    /// Inspector tag of a new symbol.
    pub blast_kind_added: &'static str,
    /// Inspector tag of a symbol whose body changed.
    pub blast_kind_modified: &'static str,
    /// Inspector tag of code that uses a changed symbol.
    pub blast_kind_reference: &'static str,
    /// Inspector tag of a test that uses a changed symbol.
    pub blast_kind_test: &'static str,
    /// Inspector title with nothing selected.
    pub blast_insp_files: &'static str,
    /// Inspector hint with nothing selected.
    pub blast_insp_hint: &'static str,
    /// Inspector: where a reference uses the changed symbol.
    pub blast_insp_call_site: &'static str,
    /// Inspector: the changed symbols a reference uses.
    pub blast_insp_targets: &'static str,
    /// Inspector: the symbol has no diff to show.
    pub blast_insp_no_diff: &'static str,
    /// Inspector: open the whole file diff.
    pub blast_expand_diff: &'static str,
    /// Inspector: open the file, with no line to go to.
    pub blast_open: &'static str,
    /// Inspector: open the file at a line.
    pub blast_open_line: fn(usize) -> String,
    /// Inspector: put the symbol in the session's message box.
    pub blast_ask_chat: &'static str,
    /// Blast Radius: the analysis is running.
    pub blast_loading: &'static str,
    /// Blast Radius: nothing analyzed yet.
    pub blast_idle: &'static str,
    /// Blast Radius: no changed code.
    pub blast_empty: &'static str,
    /// Blast Radius: the filters hide everything.
    pub blast_no_match: &'static str,
    /// Blast Radius error.
    pub blast_err_git_missing: &'static str,
    /// Blast Radius error.
    pub blast_err_not_repo: &'static str,
    /// Blast Radius error.
    pub blast_err_gh_missing: &'static str,
    /// Blast Radius error.
    pub blast_err_gh_auth: &'static str,
    /// Blast Radius error.
    pub blast_err_pr_not_local: &'static str,
    /// Blast Radius error with git's own reason.
    pub blast_err_failed: fn(&str) -> String,
    /// Prompt put in the message box: a changed symbol and its callers.
    pub blast_prompt: fn(&str, &str, &str) -> String,
    /// Prompt put in the message box: a changed symbol nothing calls.
    pub blast_prompt_alone: fn(&str, &str) -> String,
    pub blast_title: &'static str,
    pub blast_ai_review: &'static str,
    pub blast_ai_dialog_title: fn(&str) -> String,
    pub blast_ai_dialog_context: fn(&str, usize, usize, usize) -> String,
    pub blast_ai_dialog_run: &'static str,
    pub blast_ai_cancel: &'static str,
    pub blast_ai_running: &'static str,
    pub blast_ai_hide_noise: &'static str,
    pub blast_ai_tokens: fn(u64) -> String,
    pub blast_ai_failed: fn(&str) -> String,
    pub blast_ai_tag_bug: &'static str,
    pub blast_ai_tag_risk: &'static str,
    pub blast_ai_tag_check: &'static str,
    pub blast_ai_rec_approve: &'static str,
    pub blast_ai_rec_changes: &'static str,
    pub blast_ai_rec_comment: &'static str,
    pub blast_ai_sev_critical: &'static str,
    pub blast_ai_sev_medium: &'static str,
    pub blast_ai_sev_minor: &'static str,
    pub blast_ai_copy: &'static str,
    pub blast_ai_copied: &'static str,
    pub blast_ai_not_sure: &'static str,
    pub blast_ai_prompt: fn(&str) -> String,
    pub blast_ai_at_line: fn(usize) -> String,
    pub blast_close: &'static str,
    pub blast_button_tip: &'static str,
    pub bw_badge: &'static str,
    pub bw_close: &'static str,
    pub blast_tab_radius: &'static str,
    pub blast_repo: &'static str,
    pub blast_repo_tip: &'static str,
    pub blast_no_repo: &'static str,
    pub menu_blast_radius: &'static str,
}

pub const EN: Strings = Strings {
    win_expand: "Expand",
    win_collapse: "Collapse",
    win_restore: "Restore",
    win_maximize: "Maximize",
    win_close: "Close window",
    tab_move_new_window: "Move to new window",
    tab_split_right: "Split right",
    tab_split_down: "Split down",
    tab_close: "Close tab",
    tab_close_others: "Close other tabs",
    tab_drop_new_window: "New window",
    open_here: "Open",
    open_in_new_window: "Open in new window",
    menu_new_session_window: "New session in new window",
    session_agent_fallback: "agent",
    session_untitled: "New session",
    session_close: "Close session",
    session_rename_tip: "Click to rename",
    session_fork_preparing: "Preparing fork\u{2026}",
    session_fork_empty: "Nothing to fork yet",
    session_fork_busy: "Fork when the session is idle",
    session_fork_no_provider: "No provider available to fork to",
    session_fork_to: |name| format!("Fork to {name}"),
    session_fork_tip: "Fork this session to a provider",
    session_review_tip: "Have another provider review the uncommitted changes",
    session_review_no_provider: "No provider available to review",
    session_review_no_changes: "This session has not changed any file yet",
    session_review_to: |name| format!("Review with {name}"),
    session_review_running: |name| format!("{name} reviewing\u{2026}"),
    menu_review_changes: "Review diff",
    session_multi_busy: "Add models when the session is idle",
    session_multi_no_provider: "No provider available",
    session_multi_tip: "Add models to continue as a Multi-Session",
    session_open_elsewhere: |location| format!("Also open in {location} \u{2014} replies here and there will fork. Close one of them."),
    session_updated_elsewhere: "Updated elsewhere \u{2014}",
    session_reload: "Reload",
    session_status_idle: "Idle",
    session_status_streaming: "Streaming",
    session_status_needs_approval: "Needs approval",
    session_status_error: |summary| format!("Error: {summary}"),
    session_status_starting: "Starting",
    session_status_closed: "Closed",
    session_allow_tool: |tool| format!("Allow {tool}?"),
    session_review_changes: "Review changes",
    session_approve: "Approve",
    session_approve_auto: "Approve & Enable Auto",
    session_deny: "Deny",
    session_subagent_title: "Subagent",
    session_subagent_note: "This is a subagent working for the main chat. Read-only.",
    bar_fps_tip: "Frames per second. Idle: the rate Xade Code could sustain, from the last frame's CPU time.",
    bar_update_available: |version| format!("Update available: v{version}"),
    bar_update_restart: |version| format!("Restart to update: v{version}"),
    bar_update_tip: |version| format!("See what is new in Xade Code v{version} and update"),
    bar_provider_status: "Provider status",
    bar_no_directory: "No directory",
    bar_not_a_repo: "Not a git repository",
    bar_git_missing: "Git is not installed \u{2014} install it to see changes",
    bar_git_missing_tip: |url| format!("Xade Code uses git for branch and change info. Install it, then restart Xade Code ({url})."),
    bar_git_detached: |sha| format!("detached @ {sha}"),
    bar_git_unknown: "unknown",
    bar_git_head: |head| format!("git: {head}"),
    bar_git_staged: "staged",
    bar_git_modified: "modified",
    bar_git_untracked: "untracked",
    bar_git_clean: "clean",
    bar_review_changes: "Review local changes",
    menu_git: "Git",
    gw_close: "Close Git window",
    gw_badge: "Git",
    gw_title: "Git repositories",
    gw_summary: |repos, dirty, changes| format!("{repos} repos · {dirty} with changes · {changes} changes"),
    gw_scanning: "Scanning…",
    gw_partial: "Partial scan",
    gw_partial_tip: "The scan reached its limit, so some repositories may be missing.",
    gw_refresh: "Refresh",
    gw_empty: "No git repositories found",
    gw_not_scanned: "Click to scan",
    gw_loading: "reading status…",
    gw_clean: "clean",
    gw_kind_nested: "nested",
    gw_kind_submodule: "submodule",
    gw_kind_worktree: "worktree",
    gw_kind_symlink: "symlink",
    gw_kind_containing: "parent repo",
    gw_external_link: "outside workspace — not scanned",
    gw_more_files: "more changes: open the repository to see them",
    guide_close: "Close guide",
    guide_badge: "Guide",
    guide_title: "Get started",
    guide_setup_local: "Set up Local AI",
    guide_welcome: "Welcome to Xade Code",
    guide_intro: "Xade Code runs the coding agent CLIs installed on this computer, with your own login. Set up any one of these in a terminal.",
    guide_ready: |names| format!("Ready: {names}. Open a project folder to start a session."),
    guide_open_folder: "Open a folder",
    guide_check_again: "Check again",
    guide_path_hint: "Installed, but not found? Start Xade Code from your terminal with `xade .` so it sees your PATH.",
    guide_checking: "Checking\u{2026}",
    guide_ready_state: "Ready",
    guide_not_set_up: "Not set up",
    guide_not_installed: "Not installed",
    guide_not_signed_in: "Not signed in",
    guide_not_working: "Not working",
    guide_docs: "Docs",
    guide_step_install: "Install",
    guide_step_sign_in: "Sign in",
    guide_copy: "Copy",
    quota_web: "web",
    quota_not_reported: "Usage quota is not reported by the CLI.",
    quota_open_url: |host| format!("Click to open {host}"),
    quota_no_data_yet: "No usage data yet.",
    quota_five_hour: "5h session",
    quota_weekly: "Weekly",
    quota_used: |label, pct| format!("{label}: {pct:.0}% used"),
    quota_no_data: |label| format!("{label}: no data"),
    quota_resets_in: |time| format!("Resets in {time}"),
    top_home: "Sessions",
    top_workspace: "Workspace",
    top_toggle_tip: |key| format!("Sessions / Workspace ({key})"),
    top_search_hint: "Search sessions",
    top_search_tip: |key| format!("Search sessions ({key})"),
    top_shortcuts_tip: |key| format!("Keyboard shortcuts ({key})"),
    top_tile: "Tile",
    top_tile_tip: |key| format!("Re-tile windows into a grid ({key})"),
    top_settings_tip: |key| format!("Settings ({key}). Right-click to restore the defaults."),
    top_restore_settings: "Restore default settings",
    top_restore_settings_tip: "The current file is kept as settings.json.bak",
    top_all_workspaces: "All Workspaces",
    top_open_session_tip: |key| format!("Open session ({key})"),
    top_new_session: "New Session",
    top_session: "Session",
    top_select_workspace: "Select a workspace in the sidebar first",
    top_new_session_tip: |key| format!("New session ({key})"),
    top_new_terminal: "New Terminal",
    top_new_terminal_tip: |key| format!("New terminal ({key})"),
    top_no_provider: "No provider is available",
    top_multi: "Multi",
    top_new_multi_tip: |key| format!("New multi-session ({key})"),
    sidebar_workspaces: "Directories",
    sidebar_hide: "Hide sidebar",
    sidebar_show: "Show sidebar",
    sidebar_view_in_explorer: "View in explorer",
    sidebar_git_changes: "Git changes",
    sidebar_memory: "Memory",
    sidebar_close_workspace: "Close workspace",
    sidebar_collapse_tree_tip: |key| format!("Collapse file tree ({key})"),
    sidebar_collapse_tree: "Collapse file tree",
    sidebar_refreshing: "Refreshing\u{2026}",
    sidebar_refresh: "Refresh sessions",
    sidebar_refresh_tip: "Re-read the sessions of every provider now",
    menu_add_directory: "Add Directory",
    menu_sessions: "Sessions",
    menu_new_session: "New Session",
    menu_new_multi_session: "New Multi-Session",
    menu_new_terminal: "New Terminal",
    menu_open_session: "Open Session",
    menu_search_sessions: "Search Sessions",
    menu_refresh_sessions: "Refresh Sessions",
    menu_stop_turn: "Stop Turn",
    menu_toggle_auto: "Toggle Auto Mode",
    menu_toggle_voice: "Dictate",
    menu_fork_session: "Fork session",
    menu_promote_multi: "Continue as Multi-Session",
    menu_files: "Files",
    menu_new_file: "New File",
    menu_open_file: "Open File",
    menu_open_file_by_name: "Open File by Name",
    menu_reveal_in_sidebar: "Reveal in Sidebar",
    menu_collapse_file_tree: "Collapse File Tree",
    menu_save: "Save",
    menu_save_as: "Save As",
    menu_view: "View",
    menu_home_workspace: "Home / Workspace",
    menu_toggle_sidebar: "Toggle Sidebar",
    menu_find_in_window: "Find in Window",
    menu_git_changes: "Git Changes",
    menu_retile: "Re-tile Windows",
    menu_maximize_restore: "Maximize / Restore",
    menu_next_window: "Next Window",
    menu_prev_window: "Previous Window",
    menu_close_window: "Close Window",
    menu_global_memory: "Global memory",
    menu_workspace_memory: "Workspace memory",
    menu_workspace_memory_tip: "Select a workspace in the sidebar first.",
    menu_team_memory: "Team memory",
    menu_team_memory_tip: "Focus a saved team's Multi-Session first.",
    menu_teams: "Teams",
    menu_local_models: "Local models",
    menu_local_models_tip: "Run models and coding agents locally on this machine",
    menu_theme: "Theme",
    menu_settings: "Settings",
    menu_restore_settings: "Restore Default Settings",
    menu_export_backup: "Export Backup",
    menu_export_backup_tip: "Save your sessions, settings, teams and memory to one file",
    menu_import_backup: "Import Backup",
    menu_import_backup_tip: "Restore settings and add sessions from a backup file; existing sessions are kept",
    menu_shortcuts: "Shortcuts",
    menu_status: "Status",
    menu_voice: "Voice",
    menu_database: "Database",
    menu_setup_guide: "Setup guide",
    menu_help: "Help",
    menu_whats_new: "What's new",
    menu_about: "About Xade Code",
    menu_support: "Support Xade Code",
    menu_remote_relay: "Remote Relay",
    top_remote_relay_tip: "Control your sessions from a phone or browser (direct encrypted peer-to-peer)",
    remote_title: "Remote Relay",
    remote_idle_note: "Control your sessions from a phone or browser, on Wi-Fi or mobile data. Your phone's answer reaches this computer automatically; if it doesn't, paste it below.",
    remote_how: [
        "Click Start sharing: Xade Code shows a QR code.",
        "Scan it with your phone's camera and open the page.",
        "Check both screens show the same 4-digit code, then click Allow here.",
        "Drive your sessions from the phone, straight to this computer.",
    ],
    remote_start: "Start sharing",
    remote_starting: "Starting…",
    remote_scan: "Scan this code with your phone's camera. Switching networks ends the link; scan again.",
    remote_expires: |s| format!("Expires in {s}s"),
    remote_paste_expires: |s| format!("QR code expired. You can still paste the answer for {s}s."),
    remote_regenerate: "New code",
    remote_regenerating: "Making a new code…",
    remote_manual_label: "Or paste the answer shown on your phone",
    remote_manual_pair: "Pair",
    remote_manual_invalid: "That answer is not valid.",
    remote_stop: "Stop",
    remote_confirm_title: "Confirm this code",
    remote_confirm_note: "Allow only if your phone shows these same 4 digits. If it shows a different code or none, press Reject.",
    remote_allow: "Allow",
    remote_reject: "Reject",
    remote_connected: "Phone connected",
    remote_signal_measuring: "Measuring…",
    remote_signal_excellent: "Excellent",
    remote_signal_good: "Good",
    remote_signal_fair: "Fair",
    remote_signal_slow: "Slow",
    remote_metric_network: "Network",
    remote_encrypted: "End-to-end encrypted · WebRTC (DTLS), peer-to-peer",
    remote_metric_computer: "This computer",
    remote_metric_phone: "Phone",
    remote_net_fixed: "fixed port",
    remote_net_public: |a| format!("Public {a}"),
    remote_net_forwarded: |how| format!("forwarded by the router ({how})"),
    remote_net_not_forwarded: "not forwarded by the router",
    remote_net_no_public: "No public address: local network only",
    remote_path_lan: "Local Wi-Fi",
    remote_path_wan: "Direct P2P",
    remote_path_p2p: "Peer-to-peer",
    remote_no_relay: "Encrypted, no relay server",
    remote_verified_code: |code| format!("DTLS · Code {code}"),
    remote_metric_traffic: "Traffic",
    remote_traffic_sub: |rate| format!("Sent / Recv · {rate}"),
    remote_traffic_idle: "Idle",
    remote_metric_uptime: "Uptime",
    remote_reconnects: |n| match n {
        0 => "No reconnects".to_string(),
        1 => "1 reconnect".to_string(),
        n => format!("{n} reconnects"),
    },
    remote_metric_sessions: "Sessions",
    remote_live_sync: "Live sync",
    remote_reconnecting: "Phone paused",
    remote_reconnecting_note: "Waiting for your phone to reconnect. Reopen Xade Code Remote on your phone and tap Reconnect — no need to scan again.",
    remote_troubleshoot: "Can't reconnect over mobile data? Forward one port on your router",
    remote_sessions_shared: |n| match n { 1 => "1 open session shared".to_string(), n => format!("{n} open sessions shared") },
    remote_awake_note: "Your computer will not sleep while the phone is connected.",
    remote_disconnect: "Disconnect",
    remote_expired: "The pairing code expired.",
    remote_failed: "Remote Relay could not start.",
    remote_try_again: "Try again",
    remote_connecting: "Connecting to your phone…",
    remote_connecting_note: "Bring the browser back to the front on your phone so the 4-digit code can load.",
    remote_step_answer: "Answer received",
    remote_step_reach: "Reaching your phone",
    remote_step_secure: "Securing the link",
    remote_connecting_time: |e, l| format!("{e}s elapsed · gives up in {l}s"),
    remote_no_lan: "No local network found. Connect to a local network and try again.",
    remote_unreachable: "Couldn't reach the phone. Check that both are on the same local network and that the firewall allows Xade Code.",
    remote_phone_disconnected: "Phone disconnected.",
    menu_exit: "Exit",
    menu_tip: "Menu",
    sidebar_origin_all: "All",
    home_no_cli: "No coding agent CLI is installed. Set up any supported CLI to get started.",
    home_retry: "Retry",
    home_setup_guide: "Setup guide",
    home_prev: "Prev",
    home_next: "Next",
    home_page_of: |page, pages| format!("Page {page} of {pages}"),
    home_empty_search: "No sessions match your search.",
    home_empty_no_directory: "Add a directory to get started.",
    home_empty_no_sessions: "No sessions yet. Select a workspace and start a new session.",
    home_new_multi_session: "New Multi-Session",
    home_running_in: |location| format!("Running in {location} \u{2014} close it there first"),
    home_delete_forever: "Delete forever",
    home_status_closed: "Closed",
    home_status_starting: "Starting",
    home_status_idle: "Idle",
    home_status_streaming: "Streaming",
    home_status_needs_approval: "Needs approval",
    home_status_error: "Error",
    home_just_now: "just now",
    home_minutes_ago: |n| format!("{n}m ago"),
    home_hours_ago: |n| format!("{n}h ago"),
    home_days_ago: |n| format!("{n}d ago"),
    effort_default: "Default",
    effort_low: "Low",
    effort_medium: "Medium",
    effort_high: "High",
    effort_xhigh: "X-High",
    effort_max: "Max",
    auto_on: "Auto: ON",
    auto_off: "Auto: OFF",
    win_cancel: "Cancel",
    mm_remove_model: "Remove model",
    mm_auto_tip: "Auto-approve tool calls for this model",
    mm_one_off: "New (one-off)",
    mm_title_continue: "Continue as Multi-Session",
    mm_title_new: "New Multi-Session",
    mm_subtitle_promote: |ws| format!("Workspace: {ws} \u{2022} Copies this conversation's messages (without tool calls); the original session stays intact."),
    mm_subtitle_new: |ws| format!("Workspace: {ws} \u{2022} Models cannot be added or removed after start."),
    mm_team_label: "Team:",
    mm_manage: "Manage",
    mm_manage_tip: "Edit saved teams, their instructions and memory",
    mm_title_label: "Title:",
    mm_title_hint: "Optional (derived from first message if empty)",
    mm_members: "Team members",
    mm_col_handle: "Handle",
    mm_handle_tip: "Rename this member: its handle, for #handle: messages and broadcasts. Blank keeps the generated one.",
    mm_col_provider: "Provider",
    mm_col_model: "Model",
    mm_col_thinking: "Thinking",
    mm_col_auto: "Auto",
    mm_unavailable: "Not available here: pick another provider or model.",
    mm_add_model: "Add model",
    mm_save_as_team: "Save as team:",
    mm_save_as_hint: "Name (blank keeps it a one-off)",
    mm_update_team: "Update team",
    mm_update_team_tip: "Save these members to the team; Start alone does not",
    mm_start: "Start Multi-Session",
    multi_paused: |hops| format!("Broadcast auto-delivery paused after {hops} consecutive hops."),
    multi_resume: "Resume broadcasts",
    multi_awaiting: "Awaiting approval:",
    multi_review: |handle| format!("Review #{handle}"),
    multi_close: "Close multi-session",
    multi_edit_team: "Edit team",
    multi_edit_team_tip: "Members, instructions and memory",
    multi_update_team: "Update team",
    multi_update_team_tip: "Save these models and efforts to the team",
    multi_copy_team: "Copy as new team",
    multi_copy_team_tip: "These models, with this team's instructions and memory",
    multi_save_team: "Save team",
    multi_team_name_hint: "Team name",
    multi_tab_team: "Team",
    multi_locked: "(locked)",
    multi_thinking_tip: "Thinking",
    multi_stop: "Stop",
    multi_team_ready: "Your team is ready. Send a prompt to everyone, or address one model with #handle: message.",
    welcome_single: |cli| format!("{cli} is ready. What are we building?"),
    multi_responding: "responding\u{2026}",
    multi_thinking_tokens: |n| format!("Thinking\u{2026} ~{n} tokens"),
    multi_to_all: "To: All",
    multi_to_handle: |handle| format!("To: #{handle}"),
    multi_to_team: |handle| format!("#{handle} \u{2192} Team"),
    multi_to_members: |sender, targets| format!("#{sender} \u{2192} {targets}"),
    multi_model_to_model: "Model-to-model",
    multi_hint_busy: |keys| format!("Message all models or #handle: ({keys})"),
    multi_hint_send: |key| format!("Message all models or #handle: ({key} to send)"),
    multi_stop_all: "All",
    multi_stop_all_tip: "Stop all running models and clear queued broadcasts",
    multi_target_not_running: "Target model is not running",
    multi_type_message: "Type a message to send",
    multi_queue_tip: |other| format!("Queue: sent when the turn ends ({other} to steer)"),
    multi_steer_tip: |other| format!("Steer: sent into the running turn ({other} to queue)"),
    multi_to: "To:",
    multi_all: "All",
    multi_steer: "Steer",
    multi_queue: "Queue",
    multi_steer_now_tip: |other| format!("Send immediately into running turn ({other})"),
    multi_queue_later_tip: |other| format!("Queue until running turn finishes ({other})"),
    db_close: "Close database",
    db_badge: "Database",
    db_title: "SQLite database",
    db_refresh: "Refresh",
    db_tab_overview: "Overview",
    db_tab_schema: "Schema",
    db_card_disk: "On disk",
    db_card_wal: "WAL / SHM",
    db_card_free: "Free pages",
    db_card_schema: "Schema",
    db_col_table: "Table",
    db_col_rows: "Rows",
    db_col_cols: "Cols",
    db_col_indexes: "Indexes",
    db_fts_badge: "FTS5",
    db_pk: "PK",
    db_fk: "FK",
    db_loading: "Reading the database…",
    db_error: |e| format!("Could not read the database: {e}"),
    db_rows_n: |n| if n == 1 { "1 row".to_string() } else { format!("{n} rows") },
    db_card_sqlite: "SQLite",
    db_card_connections: "Connections",
    db_card_pages: "Pages",
    db_card_objects: "Objects",
    db_sub_connections: "1 writer thread \u{b7} 1 reader",
    db_sub_writer_stopped: "writer stopped \u{b7} 1 reader",
    db_sub_timeout: |ms| format!("timeout {ms} ms"),
    db_sub_pages: |page, cache| format!("{page}/page \u{b7} {cache} cache"),
    db_sub_objects: |tables, triggers| format!("{tables} tables \u{b7} {triggers} triggers"),
    blast_source_tree: "Working tree",
    blast_source_refs: "Branches",
    blast_source_pr: "GitHub PR",
    blast_analyze: "Analyze",
    blast_base: "Base",
    blast_head: "Head",
    blast_pick_ref: "Pick a branch",
    blast_search_ref: "Filter branches or type a ref",
    blast_no_ref_match: "No matching branches",
    blast_refresh_branches: "Refresh branches",
    blast_pr_hint: "PR number, URL or branch",
    blast_pr_note: "Fetching a pull request writes its commits into .git",
    blast_hide_tests: "Hide tests",
    blast_search_hint: "Search symbols",
    blast_fit: "Fit",
    blast_fit_tip: "Fit the schematic to the view",
    blast_zoom_in: "Zoom in",
    blast_zoom_out: "Zoom out",
    blast_zoom_reset: "Reset zoom to 100%",
    blast_v_modified: |n| format!("{n} modified"),
    blast_v_signature: |n| if n == 1 { "1 signature break".to_string() } else { format!("{n} signature breaks") },
    blast_v_deleted: |n, refs| format!("{n} deleted ({refs} live refs)"),
    blast_v_refs: |n, files| format!("{n} references in {files} files"),
    blast_v_untested: |n| format!("{n} untested"),
    blast_v_noise: |n| format!("+{n} noise files collapsed"),
    blast_v_filter_tip: "Click to filter the schematic; click again to clear",
    blast_tag_sig: "SIG",
    blast_tag_del: "DEL",
    blast_tag_add: "ADD",
    blast_conf_import: "[import]",
    blast_conf_name: "[name]",
    blast_conf_low: "[low]",
    blast_group_symbols: |n| {
        if n == 1 {
            "1 symbol".into()
        } else {
            format!("{n} symbols")
        }
    },
    blast_kind_signature: "SIGNATURE CHANGED",
    blast_kind_deleted: "DELETED",
    blast_kind_added: "ADDED",
    blast_kind_modified: "MODIFIED",
    blast_kind_reference: "REFERENCE",
    blast_kind_test: "TEST",
    blast_insp_files: "Changed files",
    blast_insp_hint: "Click a plate to see what changed there",
    blast_insp_call_site: "Call site",
    blast_insp_targets: "Uses changed code",
    blast_insp_no_diff: "No diff to show",
    blast_expand_diff: "Expand Diff",
    blast_open: "Open",
    blast_open_line: |n| format!("Open :{n}"),
    blast_ask_chat: "Ask in chat",
    blast_loading: "Analyzing\u{2026}",
    blast_idle: "Pick what to compare, then press Analyze",
    blast_empty: "Nothing changed",
    blast_no_match: "Nothing matches these filters",
    blast_err_git_missing: "git is not installed",
    blast_err_not_repo: "This folder is not a git repository",
    blast_err_gh_missing: "The GitHub CLI (gh) is not installed",
    blast_err_gh_auth: "Not signed in to GitHub. Run `gh auth login` in a terminal, then try again.",
    blast_err_pr_not_local: "This pull request's repository is not a remote of this repo",
    blast_err_failed: |why| format!("Analysis failed: {why}"),
    blast_prompt: |target, change, callers| format!("Review the impact of this change ({change}): {target}\nAffected callers:\n{callers}"),
    blast_prompt_alone: |target, change| format!("Review the impact of this change ({change}): {target}\nNo callers were found."),
    blast_title: "Blast Radius",
    blast_ai_review: "AI Review",
    blast_ai_dialog_title: |name| format!("AI Review with {name}"),
    blast_ai_dialog_context: |source, symbols, refs, breaks| {
        let sym_word = if symbols == 1 {
            "modified symbol"
        } else {
            "modified symbols"
        };
        let ref_word = if refs == 1 { "reference" } else { "references" };
        let brk_word = if breaks == 1 {
            "signature break"
        } else {
            "signature breaks"
        };
        let counts = format!("{symbols} {sym_word} \u{b7} {refs} {ref_word} \u{b7} {breaks} {brk_word}");
        if source.is_empty() {
            counts
        } else {
            format!("{source} \u{b7} {counts}")
        }
    },
    blast_ai_dialog_run: "Run",
    blast_ai_cancel: "Cancel",
    blast_ai_running: "Reviewing\u{2026}",
    blast_ai_hide_noise: "Hide noise",
    blast_ai_at_line: |n| format!(" (line {n})"),
    blast_ai_tokens: |n| format!("{n} tokens"),
    blast_ai_failed: |why| format!("AI review failed: {why}"),
    blast_ai_tag_bug: "BUG",
    blast_ai_tag_risk: "RISK",
    blast_ai_tag_check: "CHECK",
    blast_ai_rec_approve: "APPROVE",
    blast_ai_rec_changes: "REQUEST CHANGES",
    blast_ai_rec_comment: "NEEDS REVIEW",
    blast_ai_sev_critical: "CRITICAL",
    blast_ai_sev_medium: "MEDIUM",
    blast_ai_sev_minor: "MINOR",
    blast_ai_copy: "Copy",
    blast_ai_copied: "Copied",
    blast_ai_not_sure: "An AI read of this change; it can be wrong.",
    blast_ai_prompt: |notes| format!("\nNotes from an AI review of the whole change (they may be wrong, verify them):\n{notes}"),
    blast_close: "Close",
    blast_button_tip: "Show the blast radius of these changes",
    bw_badge: "Blast",
    bw_close: "Close Blast Radius window",
    blast_tab_radius: "Blast Radius",
    blast_repo: "Repository",
    blast_repo_tip: "Show the blast radius of this repository's changes",
    blast_no_repo: "No repository found in this workspace.",
    menu_blast_radius: "Blast Radius",
};
