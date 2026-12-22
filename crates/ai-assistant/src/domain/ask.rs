//! What the user asks the agent.

use thiserror::Error;

/// Longer than anyone types into a question box.
pub const MAX_QUESTION_CHARS: usize = 4_000;

/// One request to the agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// Review the whole pull request: the first turn of a session.
    FullReview,
    /// A question of the user's, about the pull request: a first turn, or
    /// a follow-up in the same session.
    Question(Question),
}

/// A question the user typed: not empty, and not huge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question(String);

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum QuestionError {
    #[error("Type a question first.")]
    Empty,
    #[error("A question can be at most {MAX_QUESTION_CHARS} characters.")]
    TooLong,
}

impl Question {
    pub fn parse(text: &str) -> Result<Self, QuestionError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(QuestionError::Empty);
        }
        if text.chars().count() > MAX_QUESTION_CHARS {
            return Err(QuestionError::TooLong);
        }
        Ok(Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_is_trimmed_not_empty_and_bounded() {
        assert_eq!(Question::parse("  why?\n").unwrap().as_str(), "why?");
        assert_eq!(Question::parse(" \n\t"), Err(QuestionError::Empty));
        assert!(Question::parse(&"x".repeat(MAX_QUESTION_CHARS)).is_ok());
        assert_eq!(
            Question::parse(&"x".repeat(MAX_QUESTION_CHARS + 1)),
            Err(QuestionError::TooLong)
        );
    }
}
