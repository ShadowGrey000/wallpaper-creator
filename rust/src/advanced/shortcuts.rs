//! 17.03 Desktop shortcuts prototype.
//!
//! Checks runtime capability first (Wallpaper Engine SceneScript has no
//! documented app-launch boundary), then provides a local user-configured
//! allowlist of fixed app IDs with deliberate activation and mocked actions.
//! Project-supplied commands and unknown IDs are strictly rejected.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RuntimeCapabilityCheck {
    pub target_runtime: String,
    pub scene_script_launch_supported: bool,
    pub requires_local_launcher: bool,
    pub reason: String,
}

pub fn check_runtime_capability() -> RuntimeCapabilityCheck {
    RuntimeCapabilityCheck {
        target_runtime: "Wallpaper Engine SceneScript".into(),
        scene_script_launch_supported: false,
        requires_local_launcher: true,
        reason: "No documented Wallpaper Engine SceneScript API permits launching external desktop apps; use a local user-configured launcher with a fixed allowlist.".into(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ApprovedShortcut {
    pub id: String,
    pub label: String,
    pub action_token: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ShortcutAllowlist {
    entries: BTreeMap<String, ApprovedShortcut>,
}

impl ShortcutAllowlist {
    pub fn default_local() -> Self {
        let mut entries = BTreeMap::new();
        for (id, label, token) in [
            ("notes", "Notes", "local-action://notes"),
            ("calculator", "Calculator", "local-action://calculator"),
            ("music-player", "Music Player", "local-action://music-player"),
        ] {
            entries.insert(
                id.into(),
                ApprovedShortcut {
                    id: id.into(),
                    label: label.into(),
                    action_token: token.into(),
                },
            );
        }
        Self { entries }
    }

    pub fn lookup(&self, id: &str) -> Option<&ApprovedShortcut> {
        self.entries.get(id)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProjectShortcutRequest {
    pub shortcut_id: String,
    /// Must always be None; any project-supplied command is rejected.
    pub raw_command: Option<String>,
    /// Must always be empty; project-supplied arguments are rejected.
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum ActivationGesture {
    Hover,
    PassiveTimer,
    SingleClick,
    DoubleClick,
    ConfirmedClick { confirmed: bool },
    ExplicitHotkey,
}

impl ActivationGesture {
    pub fn is_deliberate(self) -> bool {
        matches!(
            self,
            Self::DoubleClick | Self::ConfirmedClick { confirmed: true } | Self::ExplicitHotkey
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum LaunchError {
    ProjectCommandRejected,
    DeliberateActivationRequired,
    UnknownShortcutId(String),
}

pub trait ShortcutExecutor {
    fn execute_approved(&mut self, shortcut: &ApprovedShortcut) -> Result<(), LaunchError>;
}

#[derive(Debug, Default, Clone)]
pub struct MockShortcutExecutor {
    pub launched_ids: Vec<String>,
}

impl ShortcutExecutor for MockShortcutExecutor {
    fn execute_approved(&mut self, shortcut: &ApprovedShortcut) -> Result<(), LaunchError> {
        self.launched_ids.push(shortcut.id.clone());
        Ok(())
    }
}

pub struct LocalShortcutLauncher<E: ShortcutExecutor> {
    pub capability: RuntimeCapabilityCheck,
    pub allowlist: ShortcutAllowlist,
    pub executor: E,
}

impl<E: ShortcutExecutor> LocalShortcutLauncher<E> {
    pub fn new(allowlist: ShortcutAllowlist, executor: E) -> Self {
        Self {
            capability: check_runtime_capability(),
            allowlist,
            executor,
        }
    }

    pub fn activate(
        &mut self,
        request: &ProjectShortcutRequest,
        gesture: ActivationGesture,
    ) -> Result<ApprovedShortcut, LaunchError> {
        if request.raw_command.is_some()
            || !request.args.is_empty()
            || looks_like_command(&request.shortcut_id)
        {
            return Err(LaunchError::ProjectCommandRejected);
        }
        if !gesture.is_deliberate() {
            return Err(LaunchError::DeliberateActivationRequired);
        }
        let Some(approved) = self.allowlist.lookup(&request.shortcut_id).cloned() else {
            return Err(LaunchError::UnknownShortcutId(request.shortcut_id.clone()));
        };
        self.executor.execute_approved(&approved)?;
        Ok(approved)
    }
}

fn looks_like_command(id: &str) -> bool {
    id.contains(['/', '\\', ' ', ';', '|', '&', '$', '`', '"', '\'']) || id.contains("://")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unknown_ids_project_commands_and_accidental_activation() {
        let mut launcher = LocalShortcutLauncher::new(
            ShortcutAllowlist::default_local(),
            MockShortcutExecutor::default(),
        );
        assert!(!launcher.capability.scene_script_launch_supported);
        assert!(launcher.capability.requires_local_launcher);

        // Unknown ID cannot launch anything.
        let unknown = ProjectShortcutRequest {
            shortcut_id: "unknown-app".into(),
            raw_command: None,
            args: Vec::new(),
        };
        assert_eq!(
            launcher.activate(&unknown, ActivationGesture::DoubleClick),
            Err(LaunchError::UnknownShortcutId("unknown-app".into()))
        );

        // Project-supplied command or arguments are always rejected.
        let supplied_cmd = ProjectShortcutRequest {
            shortcut_id: "notes".into(),
            raw_command: Some("cmd.exe /c calc".into()),
            args: Vec::new(),
        };
        assert_eq!(
            launcher.activate(&supplied_cmd, ActivationGesture::DoubleClick),
            Err(LaunchError::ProjectCommandRejected)
        );

        let supplied_args = ProjectShortcutRequest {
            shortcut_id: "notes".into(),
            raw_command: None,
            args: vec!["--flag".into()],
        };
        assert_eq!(
            launcher.activate(&supplied_args, ActivationGesture::DoubleClick),
            Err(LaunchError::ProjectCommandRejected)
        );

        // Non-deliberate activation cannot launch an approved shortcut.
        let approved = ProjectShortcutRequest {
            shortcut_id: "notes".into(),
            raw_command: None,
            args: Vec::new(),
        };
        for accidental in [
            ActivationGesture::Hover,
            ActivationGesture::PassiveTimer,
            ActivationGesture::SingleClick,
            ActivationGesture::ConfirmedClick { confirmed: false },
        ] {
            assert_eq!(
                launcher.activate(&approved, accidental),
                Err(LaunchError::DeliberateActivationRequired)
            );
        }
        assert!(launcher.executor.launched_ids.is_empty());

        // Deliberate activation launches the approved mocked shortcut.
        let launched = launcher
            .activate(&approved, ActivationGesture::ConfirmedClick { confirmed: true })
            .expect("approved shortcut should launch on deliberate activation");
        assert_eq!(launched.id, "notes");
        assert_eq!(launcher.executor.launched_ids, vec!["notes"]);
    }
}
