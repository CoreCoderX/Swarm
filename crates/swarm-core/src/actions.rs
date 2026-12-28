//! Completion actions requested when a torrent finishes downloading.
//!
//! `swarm-core` is headless: it validates these settings and emits a typed
//! [`CompletionActions`](crate::CompletionActions) request in
//! [`CoreEvent::TorrentCompleted`](crate::CoreEvent::TorrentCompleted). The
//! platform shell performs the notification, opens the folder, or launches
//! the program with an argument vector (never a shell string). Running a
//! program is off by default and only enabled by explicit configuration.

use serde::{Deserialize, Serialize};

use crate::error::CoreError;

/// Inclusive maximum byte length of the program path or name.
pub const MAX_PROGRAM_BYTES: usize = 1_024;

/// Inclusive maximum number of program arguments.
pub const MAX_PROGRAM_ARGS: usize = 32;

/// Inclusive maximum byte length of one program argument.
pub const MAX_ARG_BYTES: usize = 2_048;

/// A program to launch when a torrent completes.
///
/// The program is passed as an executable plus an argument vector; no shell
/// interpolation is ever applied, and torrent-controlled values are not
/// substituted by the core.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProgramAction {
    /// Executable path or name.
    pub program: String,
    /// Argument vector passed verbatim.
    pub args: Vec<String>,
}

impl ProgramAction {
    /// Validates the program string and argument vector.
    pub fn validate(&self) -> Result<(), CoreError> {
        if self.program.trim().is_empty() {
            return Err(CoreError::InvalidInput {
                field: "program",
                rule: "empty",
            });
        }
        if self.program.chars().any(char::is_control) {
            return Err(CoreError::InvalidInput {
                field: "program",
                rule: "control_character",
            });
        }
        if self.program.len() > MAX_PROGRAM_BYTES {
            return Err(CoreError::InvalidInput {
                field: "program",
                rule: "too_long",
            });
        }
        if self.args.len() > MAX_PROGRAM_ARGS {
            return Err(CoreError::InvalidInput {
                field: "args",
                rule: "too_many",
            });
        }
        for arg in &self.args {
            if arg.len() > MAX_ARG_BYTES {
                return Err(CoreError::InvalidInput {
                    field: "args",
                    rule: "too_long",
                });
            }
            if arg.chars().any(char::is_control) {
                return Err(CoreError::InvalidInput {
                    field: "args",
                    rule: "control_character",
                });
            }
        }
        Ok(())
    }
}

/// Actions requested when a torrent finishes downloading.
///
/// Defaults: notifications on, opening the folder off, and running a program
/// off (`None`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct CompletionActions {
    /// Request a desktop notification.
    pub notify: bool,
    /// Request opening the torrent's output folder.
    pub open_folder: bool,
    /// Optional program to launch; disabled by default.
    pub run_program: Option<ProgramAction>,
}

impl Default for CompletionActions {
    fn default() -> Self {
        Self {
            notify: true,
            open_folder: false,
            run_program: None,
        }
    }
}

impl CompletionActions {
    /// Validates the optional program action.
    pub fn validate(&self) -> Result<(), CoreError> {
        if let Some(program) = &self.run_program {
            program.validate()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CompletionActions, MAX_ARG_BYTES, MAX_PROGRAM_ARGS, MAX_PROGRAM_BYTES, ProgramAction,
    };
    use crate::error::CoreError;

    #[test]
    fn defaults_keep_run_program_disabled() {
        let actions = CompletionActions::default();
        assert!(actions.notify);
        assert!(!actions.open_folder);
        assert!(actions.run_program.is_none());
        assert_eq!(actions.validate(), Ok(()));
        let parsed: CompletionActions =
            serde_json::from_str("{}").expect("defaults fill missing fields");
        assert_eq!(parsed, actions);
    }

    #[test]
    fn validates_program_and_arguments() {
        let valid = CompletionActions {
            notify: false,
            open_folder: true,
            run_program: Some(ProgramAction {
                program: "swarm-hook".to_owned(),
                args: vec!["--done".to_owned(), "value".to_owned()],
            }),
        };
        assert_eq!(valid.validate(), Ok(()));
        let empty = ProgramAction {
            program: "   ".to_owned(),
            args: Vec::new(),
        };
        assert_eq!(
            empty.validate(),
            Err(CoreError::InvalidInput {
                field: "program",
                rule: "empty"
            })
        );
        let control = ProgramAction {
            program: "bad\nprogram".to_owned(),
            args: Vec::new(),
        };
        assert_eq!(
            control.validate(),
            Err(CoreError::InvalidInput {
                field: "program",
                rule: "control_character"
            })
        );
        let long_program = ProgramAction {
            program: "p".repeat(MAX_PROGRAM_BYTES.saturating_add(1)),
            args: Vec::new(),
        };
        assert_eq!(
            long_program.validate(),
            Err(CoreError::InvalidInput {
                field: "program",
                rule: "too_long"
            })
        );
        let too_many_args = ProgramAction {
            program: "hook".to_owned(),
            args: vec![String::new(); MAX_PROGRAM_ARGS.saturating_add(1)],
        };
        assert_eq!(
            too_many_args.validate(),
            Err(CoreError::InvalidInput {
                field: "args",
                rule: "too_many"
            })
        );
        let long_arg = ProgramAction {
            program: "hook".to_owned(),
            args: vec!["a".repeat(MAX_ARG_BYTES.saturating_add(1))],
        };
        assert_eq!(
            long_arg.validate(),
            Err(CoreError::InvalidInput {
                field: "args",
                rule: "too_long"
            })
        );
        let control_arg = ProgramAction {
            program: "hook".to_owned(),
            args: vec!["bad\targ".to_owned()],
        };
        assert_eq!(
            control_arg.validate(),
            Err(CoreError::InvalidInput {
                field: "args",
                rule: "control_character"
            })
        );
    }

    #[test]
    fn completion_actions_serde_round_trip_and_reject_unknown_fields() {
        let actions = CompletionActions {
            notify: false,
            open_folder: false,
            run_program: Some(ProgramAction {
                program: "/usr/bin/notify".to_owned(),
                args: vec!["done".to_owned()],
            }),
        };
        let json = serde_json::to_string(&actions).expect("serialize actions");
        assert_eq!(
            json,
            r#"{"notify":false,"openFolder":false,"runProgram":{"program":"/usr/bin/notify","args":["done"]}}"#
        );
        let parsed: CompletionActions = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(parsed, actions);
        assert!(serde_json::from_str::<CompletionActions>(r#"{"extra":1}"#).is_err());
    }
}
