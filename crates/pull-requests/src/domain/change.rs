//! Changing a pull request: who may, and what is sent.

use revu_kernel::{CommitSha, PullRequestRef};

use super::PullRequestState;

/// How a pull request is merged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MergeMethod {
    Merge,
    Squash,
    Rebase,
}

impl MergeMethod {
    /// Every method, in the order the merge box lists them.
    pub const ALL: [Self; 3] = [Self::Merge, Self::Squash, Self::Rebase];

    /// As GitHub's button says it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Merge => "Create a merge commit",
            Self::Squash => "Squash and merge",
            Self::Rebase => "Rebase and merge",
        }
    }

    /// One word, for a status line.
    pub fn name(self) -> &'static str {
        match self {
            Self::Merge => "merge commit",
            Self::Squash => "squash",
            Self::Rebase => "rebase",
        }
    }
}

/// GitHub's word on whether it can merge now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeReadiness {
    Ready,
    Unstable,
    Blocked,
    Behind,
    Conflicts,
    Unknown,
}

impl MergeReadiness {
    /// What to warn about before merging; `None` when ready.
    pub fn note(self) -> Option<&'static str> {
        match self {
            Self::Ready => None,
            Self::Unstable => Some("some checks are failing or still running"),
            Self::Blocked => Some("blocked by the branch rules: reviews or required checks"),
            Self::Behind => Some("behind its base branch"),
            Self::Conflicts => Some("it has conflicts with its base branch"),
            Self::Unknown => Some("GitHub hasn't worked out yet whether it can merge"),
        }
    }
}

/// Where a pull request was picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picked {
    /// On the *My repos* tab.
    MyRepos,
    Elsewhere,
}

/// What GitHub says about a pull request, read before a change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeOptions {
    pub id: PullRequestRef,
    /// GitHub's own id for it: what a change names.
    pub node_id: String,
    pub title: String,
    pub state: PullRequestState,
    pub is_draft: bool,
    pub base_branch: String,
    pub head_sha: CommitSha,
    pub authored_by_me: bool,
    /// The methods the repository allows, in `MergeMethod::ALL` order.
    pub methods: Vec<MergeMethod>,
    /// GitHub's default for me here.
    pub default_method: Option<MergeMethod>,
    pub readiness: MergeReadiness,
}

/// Why revu won't change a pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("it is already merged")]
    Merged,
    #[error("it is already closed")]
    Closed,
    #[error("it isn't yours, and it wasn't picked on the My repos tab")]
    NotYours,
    #[error("it is a draft: mark it ready on GitHub first")]
    Draft,
    #[error("the repository allows no merge method")]
    NoMethod,
    #[error("the repository doesn't allow that merge method")]
    MethodNotAllowed,
}

/// A draft-state change revu agreed to send. Built only by
/// [`ChangeOptions::toggle_draft`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftChange {
    id: PullRequestRef,
    node_id: String,
    to_draft: bool,
}

impl DraftChange {
    /// The pull request to change.
    pub fn pull_request(&self) -> &PullRequestRef {
        &self.id
    }

    /// GitHub's id of the pull request.
    pub fn node_id(&self) -> &str {
        &self.node_id
    }

    /// Whether it becomes a draft; `false` marks it ready for review.
    pub fn to_draft(&self) -> bool {
        self.to_draft
    }
}

/// A merge revu agreed to send. Built only by [`ChangeOptions::merge`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Merge {
    id: PullRequestRef,
    method: MergeMethod,
    head: CommitSha,
}

impl Merge {
    /// The pull request to merge.
    pub fn pull_request(&self) -> &PullRequestRef {
        &self.id
    }

    /// The method to merge with.
    pub fn method(&self) -> MergeMethod {
        self.method
    }

    /// The head commit read before the merge; GitHub merges only this one.
    pub fn head(&self) -> &CommitSha {
        &self.head
    }
}

/// A close revu agreed to send. Built only by [`ChangeOptions::close`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Close {
    id: PullRequestRef,
}

impl Close {
    /// The pull request to close.
    pub fn pull_request(&self) -> &PullRequestRef {
        &self.id
    }
}

impl ChangeOptions {
    /// The change to the other draft state, if I may make it.
    pub fn toggle_draft(&self, picked: Picked) -> Result<DraftChange, Refusal> {
        self.check_open(picked)?;
        Ok(DraftChange {
            id: self.id.clone(),
            node_id: self.node_id.clone(),
            to_draft: !self.is_draft,
        })
    }

    /// Whether I may merge it, and the method to offer first.
    pub fn can_merge(&self, picked: Picked) -> Result<MergeMethod, Refusal> {
        self.check_open(picked)?;
        if self.is_draft {
            return Err(Refusal::Draft);
        }
        match self.default_method {
            Some(default) if self.methods.contains(&default) => Ok(default),
            _ => self.methods.first().copied().ok_or(Refusal::NoMethod),
        }
    }

    /// Whether I may close it.
    pub fn can_close(&self, picked: Picked) -> Result<(), Refusal> {
        self.check_open(picked)
    }

    /// The merge with `method`, if I may merge and the repository allows it.
    pub fn merge(&self, method: MergeMethod, picked: Picked) -> Result<Merge, Refusal> {
        self.can_merge(picked)?;
        if !self.methods.contains(&method) {
            return Err(Refusal::MethodNotAllowed);
        }
        Ok(Merge {
            id: self.id.clone(),
            method,
            head: self.head_sha.clone(),
        })
    }

    /// The close, if I may close it.
    pub fn close(&self, picked: Picked) -> Result<Close, Refusal> {
        self.can_close(picked)?;
        Ok(Close {
            id: self.id.clone(),
        })
    }

    fn check_open(&self, picked: Picked) -> Result<(), Refusal> {
        match self.state {
            PullRequestState::Merged => return Err(Refusal::Merged),
            PullRequestState::Closed => return Err(Refusal::Closed),
            PullRequestState::Open => {}
        }
        if !self.authored_by_me && picked != Picked::MyRepos {
            return Err(Refusal::NotYours);
        }
        Ok(())
    }
}

/// Why a change didn't go through.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChangeError {
    #[error("not authorized: {0}")]
    Unauthorized(String),
    #[error("not found, or your token can't change it: {0}")]
    NotFound(String),
    #[error("GitHub refused: {0}")]
    Refused(String),
    #[error("rate limited; nothing was changed, try again in a few minutes")]
    RateLimited,
    #[error(
        "no clear answer from GitHub ({0}); it may have gone through, so look before trying again"
    )]
    Unknown(String),
    #[error("{0}")]
    Failed(String),
}

impl ChangeError {
    /// Whether it may have gone through after all.
    pub fn may_have_changed(&self) -> bool {
        matches!(self, Self::Unknown(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

    fn options() -> ChangeOptions {
        ChangeOptions {
            id: PullRequestRef::new("o/r".parse().unwrap(), 7).unwrap(),
            node_id: "PR_kwDO7".into(),
            title: "PR 7".into(),
            state: PullRequestState::Open,
            is_draft: false,
            base_branch: "main".into(),
            head_sha: CommitSha::new(HEAD).unwrap(),
            authored_by_me: true,
            methods: MergeMethod::ALL.to_vec(),
            default_method: Some(MergeMethod::Merge),
            readiness: MergeReadiness::Ready,
        }
    }

    #[test]
    fn a_merged_or_closed_pull_request_is_refused_first() {
        let mut merged = options();
        merged.state = PullRequestState::Merged;
        merged.authored_by_me = false;
        assert_eq!(merged.can_merge(Picked::Elsewhere), Err(Refusal::Merged));
        assert_eq!(merged.toggle_draft(Picked::Elsewhere), Err(Refusal::Merged));
        let mut closed = options();
        closed.state = PullRequestState::Closed;
        closed.is_draft = true;
        assert_eq!(closed.can_merge(Picked::Elsewhere), Err(Refusal::Closed));
        assert_eq!(closed.can_close(Picked::Elsewhere), Err(Refusal::Closed));
    }

    #[test]
    fn someone_elses_pull_request_is_refused_unless_picked_on_my_repos() {
        let mut theirs = options();
        theirs.authored_by_me = false;
        assert_eq!(theirs.can_merge(Picked::Elsewhere), Err(Refusal::NotYours));
        assert_eq!(theirs.can_close(Picked::Elsewhere), Err(Refusal::NotYours));
        assert!(theirs.can_merge(Picked::MyRepos).is_ok());
        assert!(theirs.close(Picked::MyRepos).is_ok());
    }

    #[test]
    fn my_own_pull_request_is_allowed_from_anywhere() {
        assert!(options().can_merge(Picked::Elsewhere).is_ok());
        assert!(options().close(Picked::Elsewhere).is_ok());
    }

    #[test]
    fn a_draft_cannot_merge_but_can_close_and_toggle() {
        let mut draft = options();
        draft.is_draft = true;
        assert_eq!(draft.can_merge(Picked::Elsewhere), Err(Refusal::Draft));
        assert!(draft.close(Picked::Elsewhere).is_ok());
        assert!(!draft.toggle_draft(Picked::Elsewhere).unwrap().to_draft());
    }

    #[test]
    fn toggling_asks_for_the_other_draft_state() {
        let change = options().toggle_draft(Picked::Elsewhere).unwrap();
        assert!(change.to_draft());
        assert_eq!(change.node_id(), "PR_kwDO7");
        assert_eq!(change.pull_request(), &options().id);
    }

    #[test]
    fn a_repository_with_no_method_refuses() {
        let mut none = options();
        none.methods.clear();
        assert_eq!(none.can_merge(Picked::Elsewhere), Err(Refusal::NoMethod));
    }

    #[test]
    fn the_first_method_is_the_default_when_allowed() {
        let mut picked = options();
        picked.methods = vec![MergeMethod::Merge, MergeMethod::Squash];
        picked.default_method = Some(MergeMethod::Squash);
        assert_eq!(picked.can_merge(Picked::Elsewhere), Ok(MergeMethod::Squash));
    }

    #[test]
    fn the_first_allowed_method_leads_when_the_default_is_not_allowed() {
        let mut picked = options();
        picked.methods = vec![MergeMethod::Merge, MergeMethod::Rebase];
        picked.default_method = Some(MergeMethod::Squash);
        assert_eq!(picked.can_merge(Picked::Elsewhere), Ok(MergeMethod::Merge));
    }

    #[test]
    fn the_first_allowed_method_leads_when_there_is_no_default() {
        let mut picked = options();
        picked.methods = vec![MergeMethod::Rebase];
        picked.default_method = None;
        assert_eq!(picked.can_merge(Picked::Elsewhere), Ok(MergeMethod::Rebase));
    }

    #[test]
    fn a_merge_carries_the_head_and_the_method() {
        let picked = options();
        let merge = picked
            .merge(MergeMethod::Squash, Picked::Elsewhere)
            .unwrap();
        assert_eq!(merge.pull_request(), &picked.id);
        assert_eq!(merge.method(), MergeMethod::Squash);
        assert_eq!(merge.head(), &picked.head_sha);
    }

    #[test]
    fn a_method_the_repository_does_not_allow_is_refused() {
        let mut picked = options();
        picked.methods = vec![MergeMethod::Merge];
        assert_eq!(
            picked.merge(MergeMethod::Rebase, Picked::Elsewhere),
            Err(Refusal::MethodNotAllowed)
        );
    }

    #[test]
    fn a_close_says_which_pull_request() {
        let picked = options();
        let close = picked.close(Picked::Elsewhere).unwrap();
        assert_eq!(close.pull_request(), &picked.id);
    }

    #[test]
    fn only_a_change_without_a_clear_answer_may_have_changed() {
        assert!(ChangeError::Unknown("timeout".into()).may_have_changed());
        assert!(!ChangeError::Refused("no".into()).may_have_changed());
        assert!(!ChangeError::RateLimited.may_have_changed());
    }

    #[test]
    fn only_ready_has_no_note() {
        assert_eq!(MergeReadiness::Ready.note(), None);
        for readiness in [
            MergeReadiness::Unstable,
            MergeReadiness::Blocked,
            MergeReadiness::Behind,
            MergeReadiness::Conflicts,
            MergeReadiness::Unknown,
        ] {
            assert!(readiness.note().is_some(), "{readiness:?}");
        }
    }
}
