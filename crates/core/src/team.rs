//! Saved teams: a reusable Multi-Session roster, its file names and the note its instructions
//! make. No I/O. Auto mode is not part of a team: it grants permission over one repository.

use serde::{Deserialize, Serialize};

use crate::ids::{ProviderId, TeamId};
use crate::model::Effort;
use crate::slug::slug;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTeamMember {
    pub provider_id: ProviderId,
    pub model_id: String,
    #[serde(default)]
    pub effort: Effort,
    /// The handle the user chose (`sanitize_handle` cleans it); blank keeps the generated one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTeam {
    pub id: TeamId,
    /// Free text; two teams may share one.
    pub name: String,
    /// In roster order, which decides each member's handle.
    pub members: Vec<SavedTeamMember>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TeamValidationError {
    #[error("A team needs a name")]
    EmptyName,
    #[error("A team needs at least one model")]
    NoMembers,
    #[error("Every team member needs a model")]
    EmptyModel,
}

pub fn validate_team(team: &SavedTeam) -> Result<(), TeamValidationError> {
    if team.name.trim().is_empty() {
        Err(TeamValidationError::EmptyName)
    } else if team.members.is_empty() {
        Err(TeamValidationError::NoMembers)
    } else if team.members.iter().any(|m| m.model_id.trim().is_empty()) {
        Err(TeamValidationError::EmptyModel)
    } else {
        Ok(())
    }
}

fn id8(id: TeamId) -> String {
    let mut hex = id.0.simple().to_string();
    hex.truncate(8);
    hex
}

/// `-<8 hex>`: how a team's folder is found whatever the team is now called.
pub fn team_id_suffix(id: TeamId) -> String {
    format!("-{}", id8(id))
}

/// `<name-slug>-<8 hex>`.
pub fn team_dir_name(name: &str, id: TeamId) -> String {
    format!("{}{}", slug(name, "team"), team_id_suffix(id))
}

/// How the name of every team's memory file starts.
pub const TEAM_MEMORY_PREFIX: &str = "team-";

/// `-<8 hex>.md`.
pub fn team_memory_suffix(id: TeamId) -> String {
    format!("{}.md", team_id_suffix(id))
}

/// `team-<name-slug>-<8 hex>.md`.
pub fn team_memory_filename(name: &str, id: TeamId) -> String {
    format!("{TEAM_MEMORY_PREFIX}{}.md", team_dir_name(name, id))
}

/// The note a member starts with, from the user's `instructions.md`; `None` when it is blank.
pub fn format_team_instructions(raw: &str) -> Option<String> {
    let body = raw.trim();
    (!body.is_empty()).then(|| format!("[Team Instructions]\n{body}\n[End Team Instructions]"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn team(name: &str, models: &[&str]) -> SavedTeam {
        SavedTeam {
            id: TeamId(uuid::Uuid::from_u128(0xa1b2_c3d4 << 96)),
            name: name.into(),
            members: models
                .iter()
                .map(|m| SavedTeamMember {
                    provider_id: ProviderId::OpenCode,
                    model_id: (*m).into(),
                    effort: Effort::XHigh,
                    name: String::new(),
                })
                .collect(),
        }
    }

    #[test]
    fn a_team_needs_a_name_and_models() {
        assert_eq!(validate_team(&team("Review", &["m"])), Ok(()));
        for (bad, why) in [
            (team("  ", &["m"]), TeamValidationError::EmptyName),
            (team("a", &[]), TeamValidationError::NoMembers),
            (team("a", &["m", " "]), TeamValidationError::EmptyModel),
        ] {
            assert_eq!(validate_team(&bad), Err(why));
        }
    }

    #[test]
    fn the_roster_file_holds_no_auto_mode() {
        let saved = team("Review", &["m"]);
        let json = serde_json::to_string(&saved).unwrap();
        assert_eq!(
            json,
            "{\"id\":\"a1b2c3d4-0000-0000-0000-000000000000\",\"name\":\"Review\",\
             \"members\":[{\"provider_id\":\"opencode\",\"model_id\":\"m\",\"effort\":\"xhigh\"}]}"
        );
        assert_eq!(serde_json::from_str::<SavedTeam>(&json).unwrap(), saved);
        // Unknown fields are skipped and a missing effort is the default.
        let edited = "{\"id\":\"a1b2c3d4-0000-0000-0000-000000000000\",\"name\":\"n\",\"x\":1,\
             \"members\":[{\"provider_id\":\"claude\",\"model_id\":\"m\",\"auto_mode\":true}]}";
        let read: SavedTeam = serde_json::from_str(edited).unwrap();
        assert_eq!(read.members[0].effort, Effort::Default);
    }

    #[test]
    fn files_are_named_after_the_team_and_found_by_its_id() {
        let id = team("", &[]).id;
        assert_eq!(team_dir_name("Review & Ship!", id), "review-ship-a1b2c3d4");
        assert_eq!(team_dir_name("審査", id), "team-a1b2c3d4");
        assert!(team_dir_name(&"long ".repeat(30), id).len() <= 40 + 9);
        assert_eq!(team_memory_filename("QA", id), "team-qa-a1b2c3d4.md");
        assert!(team_memory_filename("QA", id).ends_with(&team_memory_suffix(id)));
    }

    #[test]
    fn blank_instructions_add_nothing() {
        for blank in ["", "  \n\t\n"] {
            assert_eq!(format_team_instructions(blank), None);
        }
        assert_eq!(
            format_team_instructions("\n#opus-1 leads.\n").as_deref(),
            Some("[Team Instructions]\n#opus-1 leads.\n[End Team Instructions]")
        );
    }
}
