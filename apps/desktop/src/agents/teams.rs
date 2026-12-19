//! Saved teams as the window holds them: the list the runtime last reported (never read from
//! disk here) and which open multi-sessions belong to one.

pub mod modal;

use std::collections::HashMap;

use xade_core::{MultiMemberSpec, MultiSessionId, SavedTeam, SavedTeamMember, SessionId, TeamId};
use xade_runtime::{ManagerCmd, TeamRef};

use crate::app::{App, SessionVm};
use crate::workspace::WindowKind;

/// The order the store lists teams in.
fn sort_key(team: &SavedTeam) -> (String, uuid::Uuid) {
    (team.name.to_lowercase(), team.id.0)
}

/// A multi-session's members as a team would save them, in roster order. Auto mode stays out.
pub fn live_roster(
    member_ids: &[SessionId],
    members: &HashMap<SessionId, SessionVm>,
) -> Vec<SavedTeamMember> {
    let vms: Vec<&SessionVm> = member_ids.iter().filter_map(|id| members.get(id)).collect();
    let models: Vec<&str> = vms.iter().map(|vm| vm.session.model_id.as_str()).collect();
    let generated = xade_core::assign_handles(&models);
    vms.iter()
        .zip(generated)
        .map(|(vm, auto)| SavedTeamMember {
            provider_id: vm.session.provider_id,
            model_id: vm.session.model_id.clone(),
            effort: vm.session.effort,
            // Only a handle the user chose is kept; a generated one follows the roster.
            name: vm
                .session
                .agent_handle
                .clone()
                .filter(|h| *h != auto)
                .unwrap_or_default(),
        })
        .collect()
}

/// A saved team's roster as new members start it. Auto mode is not part of a team: members
/// start as new ones do.
pub fn team_specs(team: &SavedTeam) -> Vec<MultiMemberSpec> {
    team.members
        .iter()
        .map(|m| MultiMemberSpec {
            provider_id: m.provider_id,
            model_id: m.model_id.clone(),
            effort: m.effort,
            auto_mode: true,
            name: m.name.clone(),
        })
        .collect()
}

/// The handles a roster gets, chosen names first.
pub fn member_handles(members: &[SavedTeamMember]) -> Vec<String> {
    let named: Vec<(&str, &str)> = members
        .iter()
        .map(|m| (m.model_id.as_str(), m.name.as_str()))
        .collect();
    xade_core::assign_named_handles(&named)
}

/// `#opus-1 · #neon-1`: the handles a roster gets.
pub fn handle_list(members: &[SavedTeamMember]) -> String {
    let handles = member_handles(members);
    let tagged: Vec<String> = handles.iter().map(|h| format!("#{h}")).collect();
    tagged.join(" \u{b7} ")
}

impl App {
    pub fn saved_team(&self, id: TeamId) -> Option<&SavedTeam> {
        self.saved_teams.iter().find(|t| t.id == id)
    }

    /// The whole list, as read now: what another Xade Code process saved or deleted since counts as
    /// a save or delete here, so open dialogs follow it.
    pub(crate) fn on_teams_listed(&mut self, teams: Vec<SavedTeam>) {
        let gone: Vec<TeamId> = self
            .saved_teams
            .iter()
            .map(|t| t.id)
            .filter(|id| !teams.iter().any(|t| t.id == *id))
            .collect();
        for id in gone {
            self.on_team_deleted(id);
        }
        for team in &teams {
            if self.saved_team(team.id) != Some(team) {
                self.on_team_saved(team.clone());
            }
        }
        self.saved_teams = teams;
        self.sync_team_links();
    }

    pub(crate) fn on_team_saved(&mut self, team: SavedTeam) {
        let before = self.saved_team(team.id).cloned();
        let cmd_tx = self.cmd_tx.clone();
        if let Some(modal) = &mut self.teams_modal {
            modal.on_team_saved(before.as_ref(), &team, &|c| {
                let _ = cmd_tx.send(c);
            });
        }
        // A roster the New dialog took from this team and left alone follows it.
        if let Some(before) = &before {
            for dialog in [&mut self.multi_create, &mut self.multi_create_parked]
                .into_iter()
                .flatten()
            {
                if dialog.team == Some(team.id) && !dialog.edits(before) {
                    dialog.pick(Some(&team));
                }
            }
        }
        self.saved_teams.retain(|t| t.id != team.id);
        let at = self
            .saved_teams
            .binary_search_by_key(&sort_key(&team), sort_key)
            .unwrap_or_else(|at| at);
        self.saved_teams.insert(at, team);
        self.sync_team_links();
    }

    pub(crate) fn on_team_copied(&mut self, copy: SavedTeam) {
        let cmd_tx = self.cmd_tx.clone();
        if let Some(modal) = &mut self.teams_modal {
            modal.on_team_copied(&copy, &|c| {
                let _ = cmd_tx.send(c);
            });
        }
        self.on_team_saved(copy);
    }

    pub(crate) fn on_team_deleted(&mut self, id: TeamId) {
        self.saved_teams.retain(|t| t.id != id);
        let cmd_tx = self.cmd_tx.clone();
        if let Some(modal) = &mut self.teams_modal {
            modal.on_team_deleted(id, &self.saved_teams, &|c| {
                let _ = cmd_tx.send(c);
            });
        }
        for multi in self.multi_sessions.values_mut() {
            if multi.multi.team_id == Some(id) {
                multi.multi.team_id = None;
            }
        }
        self.memory.lock().forget_team(id);
        self.sync_team_links();
    }

    pub(crate) fn on_multi_team_linked(&mut self, multi_id: MultiSessionId, team_id: TeamId) {
        if let Some(multi) = self.multi_sessions.get_mut(&multi_id) {
            multi.multi.team_id = Some(team_id);
            multi.naming_team = None;
        }
        self.sync_team_links();
        self.refresh_cards();
    }

    /// Gives every open multi-session its saved team, after either side changed. A team that no
    /// longer exists leaves a one-off.
    pub(crate) fn sync_team_links(&mut self) {
        let mut links = HashMap::new();
        for (id, vm) in &mut self.multi_sessions {
            vm.saved_team = vm.multi.team_id.and_then(|team| {
                let saved = self.saved_teams.iter().find(|t| t.id == team)?;
                Some(TeamRef {
                    id: team,
                    name: saved.name.clone(),
                })
            });
            if let Some(team) = &vm.saved_team {
                links.insert(*id, team.clone());
            }
        }
        self.memory.lock().set_team_links(links);
    }

    /// The saved team of the focused multi-session.
    pub(crate) fn focused_team(&self) -> Option<TeamId> {
        let id = self.focused_multi_session()?;
        let team = self.multi_sessions.get(&id)?.saved_team.as_ref()?;
        Some(team.id)
    }

    pub(crate) fn list_teams(&self) {
        let _ = self.cmd_tx.send(ManagerCmd::ListTeams);
    }

    /// A memory card asked to save its one-off team: the header asks for the name.
    pub(crate) fn start_saving_team(&mut self, multi_id: MultiSessionId) {
        let Some(vm) = self.multi_sessions.get_mut(&multi_id) else {
            return;
        };
        vm.begin_naming_team();
        self.focus(WindowKind::MultiSession(multi_id));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use xade_core::{Effort, ProviderId, WorkspaceId};

    #[test]
    fn handles_follow_roster_order() {
        let member = |model: &str| SavedTeamMember {
            provider_id: ProviderId::Claude,
            model_id: model.into(),
            effort: Effort::Default,
            name: String::new(),
        };
        let mut roster = [member("claude-opus-4-6"), member("claude-opus-4-6")];
        assert_eq!(handle_list(&roster), "#opus-1 \u{b7} #opus-2");
        roster[0].name = "Ada".into();
        assert_eq!(handle_list(&roster), "#Ada \u{b7} #opus-1");
    }

    #[test]
    fn the_team_list_stays_in_store_order() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let dir = std::env::temp_dir().join(format!("xade-teams-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("db"));
        let team = |name: &str| SavedTeam {
            id: TeamId::new(),
            name: name.into(),
            members: Vec::new(),
        };
        let (b, a, mut c) = (team("beta"), team("Alpha"), team("gamma"));
        for t in [&b, &a, &c] {
            app.on_team_saved(t.clone());
        }
        let names = |app: &App| {
            app.saved_teams
                .iter()
                .map(|t| t.name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&app), ["Alpha", "beta", "gamma"]);
        c.name = "aaa".into();
        app.on_team_saved(c);
        assert_eq!(names(&app), ["aaa", "Alpha", "beta"]);
        app.on_team_deleted(a.id);
        assert_eq!(names(&app), ["aaa", "beta"]);
        assert!(app.saved_team(b.id).is_some());

        // A fresh read says what another process changed.
        let mut renamed = b.clone();
        renamed.name = "delta".into();
        let added = team("epsilon");
        app.on_teams_listed(vec![renamed.clone(), added]);
        assert_eq!(names(&app), ["delta", "epsilon"]);
        assert_eq!(app.saved_team(b.id), Some(&renamed));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_parked_new_dialog_follows_an_untouched_team_and_keeps_an_edited_one() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let dir = std::env::temp_dir().join(format!("xade-teams-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("db"));
        let before = SavedTeam {
            id: TeamId::new(),
            name: "QA".into(),
            members: vec![SavedTeamMember {
                provider_id: ProviderId::Claude,
                model_id: "old".into(),
                effort: Effort::Default,
                name: String::new(),
            }],
        };
        let mut after = before.clone();
        after.members[0].model_id = "new".into();
        for edited in [false, true] {
            app.saved_teams = vec![before.clone()];
            let mut dialog = crate::windows::multi::modal::MultiCreateState {
                workspace_id: WorkspaceId::new(),
                cwd: "/tmp".into(),
                title: String::new(),
                rows: team_specs(&before),
                team: Some(before.id),
                save_as: String::new(),
                source_session: None,
            };
            if edited {
                dialog.rows[0].model_id = "mine".into();
            }
            app.multi_create_parked = Some(dialog);
            app.on_team_saved(after.clone());
            let parked = app.multi_create_parked.as_ref().unwrap();
            assert_eq!(
                parked.rows[0].model_id == after.members[0].model_id,
                !edited
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
