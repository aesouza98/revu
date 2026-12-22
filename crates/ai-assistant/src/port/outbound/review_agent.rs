use tokio::sync::mpsc;

use crate::domain::{AgentEvent, AgentTurn, AssistError};

/// An AI agent that runs one turn. The adapter, not the prompt, is what
/// keeps it from doing harm (ARCHITECTURE §7.1): no commands, no network
/// tools, nothing read outside its working directory, no credentials in
/// its environment, and limits on time, turns and spending.
pub trait ReviewAgent: Send + Sync {
    /// Write the turn's files into a fresh working directory, start the
    /// agent there and return its events. Dropping the receiver stops it.
    fn run(&self, turn: AgentTurn) -> Result<mpsc::Receiver<AgentEvent>, AssistError>;
}
