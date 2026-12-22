use thiserror::Error;

use super::prompt::PromptError;

/// Why a turn couldn't start. Once it has started, failures arrive as
/// events instead.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AssistError {
    #[error(transparent)]
    Prompt(#[from] PromptError),
    /// The agent's program isn't installed, or can't be found on `PATH`.
    #[error("{program} isn't installed, or isn't on your PATH.")]
    NotInstalled { program: String },
    /// The agent's program is too old for the lock-down revu needs: revu
    /// won't run it without that.
    #[error(
        "{program} {found} is too old: revu needs {needed} or newer, to keep it from running commands or reading outside the pull request. Update it, then try again."
    )]
    TooOld {
        program: String,
        found: String,
        needed: String,
    },
    /// Anything else on the way to starting it.
    #[error("The assistant couldn't start: {0}")]
    Start(String),
}
