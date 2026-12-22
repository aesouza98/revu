//! Reading what you posted on a pull request, over REST: your reviews,
//! their inline comments, your conversation comments. "You" is the token's
//! account, asked once (`GET /user`).

use async_trait::async_trait;
use revu_github::MAX_PAGES;
use revu_kernel::{CommitSha, PullRequestRef};
use serde::Deserialize;
use serde::de::{DeserializeOwned, IgnoredAny};

use super::{GithubReviews, path, to_post_error};
use crate::domain::{PostError, PostedComment, PostedReview, Verdict};
use crate::port::outbound::PostedLookup;

#[async_trait]
impl PostedLookup for GithubReviews {
    async fn my_reviews(
        &self,
        pull_request: &PullRequestRef,
    ) -> Result<Vec<PostedReview>, PostError> {
        let me = self.viewer().await?;
        let reviews: Vec<ReviewDto> = self
            .whole_list(&path(pull_request, "pulls", "reviews"), "reviews")
            .await?;
        Ok(mine(
            reviews,
            &me,
            ReviewDto::author,
            ReviewDto::into_domain,
        ))
    }

    async fn review_comment_count(
        &self,
        pull_request: &PullRequestRef,
        review: u64,
    ) -> Result<usize, PostError> {
        let list = format!("reviews/{review}/comments");
        let comments: Vec<IgnoredAny> = self
            .whole_list(&path(pull_request, "pulls", &list), "inline comments")
            .await?;
        Ok(comments.len())
    }

    async fn my_comments(
        &self,
        pull_request: &PullRequestRef,
    ) -> Result<Vec<PostedComment>, PostError> {
        let me = self.viewer().await?;
        let comments: Vec<CommentDto> = self
            .whole_list(&path(pull_request, "issues", "comments"), "comments")
            .await?;
        Ok(mine(
            comments,
            &me,
            CommentDto::author,
            CommentDto::into_domain,
        ))
    }

    async fn my_replies(
        &self,
        pull_request: &PullRequestRef,
        thread: u64,
    ) -> Result<Vec<PostedComment>, PostError> {
        let me = self.viewer().await?;
        let comments: Vec<CommentDto> = self
            .whole_list(&path(pull_request, "pulls", "comments"), "inline comments")
            .await?;
        Ok(mine(
            in_thread(comments, thread),
            &me,
            CommentDto::author,
            CommentDto::into_domain,
        ))
    }
}

impl GithubReviews {
    /// The token's login, asked once.
    async fn viewer(&self) -> Result<String, PostError> {
        self.viewer
            .get_or_try_init(|| async {
                let user: UserDto = self.client.get("/user").await.map_err(to_post_error)?;
                Ok(user.login)
            })
            .await
            .cloned()
    }

    /// Every page of a list, or an error: a list cut at the page limit
    /// could miss exactly the item looked for.
    async fn whole_list<T>(&self, path: &str, what: &str) -> Result<Vec<T>, PostError>
    where
        T: DeserializeOwned + Send,
    {
        let mut items = Vec::new();
        let complete = self
            .client
            .get_pages(path, MAX_PAGES, |page: Vec<T>| items.extend(page))
            .await
            .map_err(to_post_error)?;
        whole(items, complete, what)
    }
}

/// A list cut at the page limit could miss exactly the item looked for:
/// an error, not a shorter list.
fn whole<T>(items: Vec<T>, complete: bool, what: &str) -> Result<Vec<T>, PostError> {
    if complete {
        Ok(items)
    } else {
        Err(PostError::Failed(format!("too many {what} to check")))
    }
}

/// The replies in the thread whose first comment is `thread`: GitHub points
/// every reply at it.
fn in_thread(comments: Vec<CommentDto>, thread: u64) -> Vec<CommentDto> {
    comments
        .into_iter()
        .filter(|c| c.in_reply_to_id == Some(thread))
        .collect()
}

/// The items by `me`. Logins are compared without case, as GitHub does.
fn mine<T, U>(
    items: Vec<T>,
    me: &str,
    author: fn(&T) -> Option<&str>,
    into_domain: fn(T) -> U,
) -> Vec<U> {
    items
        .into_iter()
        .filter(|item| author(item).is_some_and(|login| login.eq_ignore_ascii_case(me)))
        .map(into_domain)
        .collect()
}

#[derive(Debug, Deserialize)]
struct UserDto {
    login: String,
}

/// An account that was deleted comes as `null`.
#[derive(Debug, Deserialize)]
struct ReviewDto {
    id: u64,
    user: Option<UserDto>,
    #[serde(default)]
    body: Option<String>,
    state: String,
    #[serde(default)]
    commit_id: Option<String>,
}

impl ReviewDto {
    fn author(&self) -> Option<&str> {
        self.user.as_ref().map(|u| u.login.as_str())
    }

    fn into_domain(self) -> PostedReview {
        PostedReview {
            id: self.id,
            commit: self.commit_id.and_then(|sha| CommitSha::new(&sha).ok()),
            verdict: match self.state.as_str() {
                "APPROVED" => Some(Verdict::Approve),
                "CHANGES_REQUESTED" => Some(Verdict::RequestChanges),
                "COMMENTED" => Some(Verdict::Comment),
                _ => None,
            },
            body: self.body.unwrap_or_default(),
        }
    }
}

#[derive(Debug, Deserialize)]
struct CommentDto {
    id: u64,
    user: Option<UserDto>,
    #[serde(default)]
    body: Option<String>,
    /// Inline comments only: the thread's first comment.
    #[serde(default)]
    in_reply_to_id: Option<u64>,
}

impl CommentDto {
    fn author(&self) -> Option<&str> {
        self.user.as_ref().map(|u| u.login.as_str())
    }

    fn into_domain(self) -> PostedComment {
        PostedComment {
            id: self.id,
            body: self.body.unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reviews_are_read_and_only_yours_kept() {
        let reviews: Vec<ReviewDto> = serde_json::from_value(json!([
            {"id": 1, "user": {"login": "Ana"}, "body": "", "state": "APPROVED",
             "commit_id": "0123456789abcdef0123456789abcdef01234567",
             "submitted_at": "2026-12-21T12:03:00Z"},
            {"id": 2, "user": {"login": "bo"}, "body": "LGTM", "state": "COMMENTED",
             "commit_id": "0123456789abcdef0123456789abcdef01234567"},
            {"id": 3, "user": null, "state": "COMMENTED"},
            {"id": 4, "user": {"login": "ana"}, "body": null, "state": "DISMISSED",
             "commit_id": "0123456789abcdef0123456789abcdef01234567"}
        ]))
        .unwrap();
        let mine = mine(reviews, "ana", ReviewDto::author, ReviewDto::into_domain);
        assert_eq!(mine.len(), 2);
        assert_eq!(mine[0].id, 1);
        assert_eq!(mine[0].verdict, Some(Verdict::Approve));
        assert_eq!(mine[0].body, "");
        assert_eq!(
            mine[1].verdict, None,
            "a dismissed review isn't one revu sends"
        );
        assert_eq!(mine[1].body, "");
    }

    #[test]
    fn replies_are_yours_in_that_thread() {
        let comments: Vec<CommentDto> = serde_json::from_value(json!([
            {"id": 41, "user": {"login": "bo"}, "body": "root"},
            {"id": 50, "user": {"login": "ana"}, "body": "yes", "in_reply_to_id": 41},
            {"id": 51, "user": {"login": "bo"}, "body": "yes", "in_reply_to_id": 41},
            {"id": 52, "user": {"login": "ana"}, "body": "yes", "in_reply_to_id": 99},
            {"id": 53, "user": {"login": "ana"}, "body": "yes"}
        ]))
        .unwrap();
        let mine = mine(
            in_thread(comments, 41),
            "ana",
            CommentDto::author,
            CommentDto::into_domain,
        );
        assert_eq!(mine.iter().map(|c| c.id).collect::<Vec<_>>(), [50]);
    }

    #[test]
    fn a_cut_list_is_an_error() {
        assert_eq!(whole(vec![1, 2], true, "reviews"), Ok(vec![1, 2]));
        assert_eq!(
            whole(vec![1, 2], false, "reviews"),
            Err(PostError::Failed("too many reviews to check".into()))
        );
    }

    #[test]
    fn comments_are_read_and_only_yours_kept() {
        let comments: Vec<CommentDto> = serde_json::from_value(json!([
            {"id": 5, "user": {"login": "ana"}, "body": "thanks\nmerging",
             "created_at": "2026-12-21T12:03:00Z"},
            {"id": 6, "user": {"login": "bo"}, "body": "thanks\nmerging"}
        ]))
        .unwrap();
        let mine = mine(comments, "ana", CommentDto::author, CommentDto::into_domain);
        assert_eq!(mine.len(), 1);
        assert_eq!(mine[0].body, "thanks\nmerging");
    }
}
