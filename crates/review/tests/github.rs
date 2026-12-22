//! Posting reviews, comments and replies, end to end below the UI: the
//! review service, the GitHub adapter and the real client, against a fake
//! GitHub on this machine (`wiremock`). Nothing reaches GitHub.
//!
//! What matters most here: each post goes to the right place with exactly
//! the right body, and after no clear answer nothing is ever sent twice.

use std::sync::Arc;
use std::time::Duration;

use revu_github::{GithubClient, SecretString};
use revu_kernel::{CommitSha, DiffSide, LineAnchor, PullRequestRef};
use revu_review::adapter::github::GithubReviews;
use revu_review::application::ReviewService;
use revu_review::domain::{
    Arrival, CommentText, PostError, ReviewDraft, ReviewSubmission, Seen, Verdict,
};
use revu_review::port::inbound::ReviewCommands;
use serde_json::{Value, json};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
const ME: &str = "octocat";
const REVIEWS: &str = "/repos/acme/api/pulls/42/reviews";
const COMMENTS: &str = "/repos/acme/api/issues/42/comments";

async fn github() -> (MockServer, ReviewService) {
    let server = MockServer::start().await;
    let client =
        GithubClient::for_test_server(&SecretString::from("test-token"), server.uri()).unwrap();
    let adapter = Arc::new(GithubReviews::new(client));
    // No two-second wait before looking.
    let service = ReviewService::new(adapter.clone(), adapter).with_settle(Duration::ZERO);
    Mock::given(method("GET"))
        .and(path("/user"))
        .respond_with(ok(json!({ "login": ME })))
        .mount(&server)
        .await;
    (server, service)
}

fn ok(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

fn acme_42() -> PullRequestRef {
    PullRequestRef::new("acme/api".parse().unwrap(), 42).unwrap()
}

fn text(s: &str) -> CommentText {
    CommentText::parse(s).unwrap()
}

/// A review asking for changes, with one inline comment.
fn changes_requested() -> ReviewSubmission {
    let mut draft = ReviewDraft::new(acme_42(), CommitSha::new(HEAD).unwrap()).unwrap();
    draft.add(
        LineAnchor {
            path: "src/limits.rs".into(),
            line: 12,
            side: DiffSide::Right,
        },
        text("Why 100?"),
    );
    draft
        .prepare(Verdict::RequestChanges, Some(text("Needs a test.")))
        .unwrap()
}

/// That review as GitHub lists it once it's there.
fn listed_review(id: u64, login: &str) -> Value {
    json!({
        "id": id,
        "user": { "login": login },
        "body": "Needs a test.",
        "state": "CHANGES_REQUESTED",
        "commit_id": HEAD,
    })
}

/// Answer `GET path` with `first` the first time, then `later`.
async fn list_then(server: &MockServer, route: &str, first: Value, later: Value) {
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(ok(first))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(ok(later))
        .mount(server)
        .await;
}

async fn posts_to(server: &MockServer, route: &str) -> usize {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.method == wiremock::http::Method::POST && r.url.path() == route)
        .count()
}

// --- What is sent, and where ---

#[tokio::test]
async fn a_review_is_one_post_with_its_verdict_commit_and_comments() {
    let (server, service) = github().await;
    list_then(&server, REVIEWS, json!([]), json!([])).await;
    Mock::given(method("POST"))
        .and(path(REVIEWS))
        .and(body_json(json!({
            "commit_id": HEAD,
            "event": "REQUEST_CHANGES",
            "body": "Needs a test.",
            "comments": [{
                "path": "src/limits.rs",
                "line": 12,
                "side": "RIGHT",
                "body": "Why 100?",
            }],
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": 9 })))
        .expect(1)
        .mount(&server)
        .await;

    service.submit(changes_requested(), None).await.unwrap();
}

#[tokio::test]
async fn a_bare_approval_sends_its_event_and_nothing_else() {
    let (server, service) = github().await;
    list_then(&server, REVIEWS, json!([]), json!([])).await;
    Mock::given(method("POST"))
        .and(path(REVIEWS))
        .and(body_json(json!({ "commit_id": HEAD, "event": "APPROVE" })))
        .respond_with(ok(json!({ "id": 9 })))
        .expect(1)
        .mount(&server)
        .await;

    let draft = ReviewDraft::new(acme_42(), CommitSha::new(HEAD).unwrap()).unwrap();
    let approval = draft.prepare(Verdict::Approve, None).unwrap();
    service.submit(approval, None).await.unwrap();
}

#[tokio::test]
async fn a_comment_and_a_reply_go_to_their_own_lists() {
    let (server, service) = github().await;
    Mock::given(method("GET"))
        .respond_with(ok(json!([])))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(COMMENTS))
        .and(body_json(json!({ "body": "Thanks!" })))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": 1 })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/repos/acme/api/pulls/42/comments/5/replies"))
        .and(body_json(json!({ "body": "Done." })))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": 2 })))
        .expect(1)
        .mount(&server)
        .await;

    service
        .comment(acme_42(), text("Thanks!"), None)
        .await
        .unwrap();
    service
        .reply(acme_42(), 5, text("Done."), None)
        .await
        .unwrap();
}

#[tokio::test]
async fn your_login_is_asked_once() {
    let server = MockServer::start().await;
    let client =
        GithubClient::for_test_server(&SecretString::from("test-token"), server.uri()).unwrap();
    let adapter = Arc::new(GithubReviews::new(client));
    let service = ReviewService::new(adapter.clone(), adapter).with_settle(Duration::ZERO);
    Mock::given(path("/user"))
        .respond_with(ok(json!({ "login": ME })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(ok(json!([])))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": 1 })))
        .mount(&server)
        .await;

    service.comment(acme_42(), text("one"), None).await.unwrap();
    service.comment(acme_42(), text("two"), None).await.unwrap();
    service.submit(changes_requested(), None).await.unwrap();
}

// --- Refusals: nothing was posted ---

#[tokio::test]
async fn githubs_refusal_comes_back_in_its_words() {
    let (server, service) = github().await;
    list_then(&server, REVIEWS, json!([]), json!([])).await;
    Mock::given(method("POST"))
        .and(path(REVIEWS))
        .respond_with(ResponseTemplate::new(422).set_body_json(json!({
            "message": "Unprocessable Entity",
            "errors": ["Can not approve your own pull request"],
        })))
        .expect(1)
        .mount(&server)
        .await;

    let draft = ReviewDraft::new(acme_42(), CommitSha::new(HEAD).unwrap()).unwrap();
    let approval = draft.prepare(Verdict::Approve, None).unwrap();
    let error = service.submit(approval, None).await.unwrap_err();
    assert_eq!(
        error,
        PostError::Refused("Unprocessable Entity: Can not approve your own pull request".into())
    );
    assert!(!error.may_have_posted());
}

#[tokio::test]
async fn a_rate_limit_or_a_missing_pull_request_posted_nothing() {
    for (status, expected) in [
        (429, PostError::RateLimited),
        (
            404,
            PostError::NotFound("/repos/acme/api/issues/42/comments".into()),
        ),
    ] {
        let (server, service) = github().await;
        Mock::given(method("GET"))
            .respond_with(ok(json!([])))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(status))
            .expect(1)
            .mount(&server)
            .await;
        let error = service
            .comment(acme_42(), text("hi"), None)
            .await
            .unwrap_err();
        assert_eq!(error, expected, "{status}");
        assert!(!error.may_have_posted());
    }
}

// --- No clear answer: look, and never send twice ---

/// The Seen a look handed back, to send again with.
fn not_found(error: PostError) -> Seen {
    match error {
        PostError::Unclear {
            arrival: Arrival::NotFound(seen),
            ..
        } => seen,
        other => panic!("expected not found: {other:?}"),
    }
}

#[tokio::test]
async fn a_review_that_arrived_despite_a_502_is_found() {
    let (server, service) = github().await;
    // Before sending: none of yours. After: the one sent.
    list_then(&server, REVIEWS, json!([]), json!([listed_review(9, ME)])).await;
    Mock::given(path("/repos/acme/api/pulls/42/reviews/9/comments"))
        .respond_with(ok(json!([{ "id": 100 }])))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(REVIEWS))
        .respond_with(ResponseTemplate::new(502))
        .expect(1)
        .mount(&server)
        .await;

    let error = service.submit(changes_requested(), None).await.unwrap_err();
    assert!(
        matches!(
            &error,
            PostError::Unclear {
                arrival: Arrival::Found,
                ..
            }
        ),
        "{error:?}"
    );
    assert!(error.may_have_posted());
}

#[tokio::test]
async fn an_older_identical_review_or_someone_elses_isnt_taken_for_it() {
    let (server, service) = github().await;
    // Review 3 was there before; review 9 is the same text by someone else.
    list_then(
        &server,
        REVIEWS,
        json!([listed_review(3, ME)]),
        json!([listed_review(3, ME), listed_review(9, "someone-else")]),
    )
    .await;
    Mock::given(path_regex_comments())
        .respond_with(ok(json!([{ "id": 100 }])))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(REVIEWS))
        .respond_with(ResponseTemplate::new(502))
        .expect(1)
        .mount(&server)
        .await;

    let error = service.submit(changes_requested(), None).await.unwrap_err();
    not_found(error);
}

fn path_regex_comments() -> wiremock::matchers::PathRegexMatcher {
    wiremock::matchers::path_regex(r"^/repos/acme/api/pulls/42/reviews/\d+/comments$")
}

#[tokio::test]
async fn sending_again_looks_first_and_sends_nothing_if_it_arrived_late() {
    let (server, service) = github().await;
    // Before: none. The look after the 502: still none. The look before
    // sending again: there it is.
    Mock::given(method("GET"))
        .and(path(REVIEWS))
        .respond_with(ok(json!([])))
        .up_to_n_times(2)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(REVIEWS))
        .respond_with(ok(json!([listed_review(9, ME)])))
        .mount(&server)
        .await;
    Mock::given(path("/repos/acme/api/pulls/42/reviews/9/comments"))
        .respond_with(ok(json!([{ "id": 100 }])))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(REVIEWS))
        .respond_with(ResponseTemplate::new(502))
        .mount(&server)
        .await;

    let seen = not_found(service.submit(changes_requested(), None).await.unwrap_err());
    let error = service
        .submit(changes_requested(), Some(seen))
        .await
        .unwrap_err();
    assert!(
        matches!(
            &error,
            PostError::Unclear {
                arrival: Arrival::Found,
                ..
            }
        ),
        "{error:?}"
    );
    assert_eq!(posts_to(&server, REVIEWS).await, 1, "sent once, not twice");
}

#[tokio::test]
async fn sending_again_after_not_found_sends_once_more() {
    let (server, service) = github().await;
    Mock::given(method("GET"))
        .and(path(COMMENTS))
        .respond_with(ok(json!([])))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(COMMENTS))
        .respond_with(ResponseTemplate::new(502))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(COMMENTS))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": 7 })))
        .mount(&server)
        .await;

    let seen = not_found(
        service
            .comment(acme_42(), text("Thanks!"), None)
            .await
            .unwrap_err(),
    );
    service
        .comment(acme_42(), text("Thanks!"), Some(seen))
        .await
        .unwrap();
    assert_eq!(posts_to(&server, COMMENTS).await, 2);
}

#[tokio::test]
async fn a_comment_with_the_same_text_by_someone_else_isnt_yours() {
    let (server, service) = github().await;
    list_then(
        &server,
        COMMENTS,
        json!([]),
        json!([{ "id": 7, "user": { "login": "someone-else" }, "body": "Thanks!" }]),
    )
    .await;
    Mock::given(method("POST"))
        .and(path(COMMENTS))
        .respond_with(ResponseTemplate::new(504))
        .expect(1)
        .mount(&server)
        .await;

    let error = service
        .comment(acme_42(), text("Thanks!"), None)
        .await
        .unwrap_err();
    not_found(error);
}

#[tokio::test]
async fn a_reply_is_looked_for_in_its_own_thread() {
    let (server, service) = github().await;
    // All inline comments: the reply is there, in thread 5.
    list_then(
        &server,
        "/repos/acme/api/pulls/42/comments",
        json!([]),
        json!([
            { "id": 8, "user": { "login": ME }, "body": "Done.", "in_reply_to_id": 6 },
            { "id": 9, "user": { "login": ME }, "body": "Done.", "in_reply_to_id": 5 },
        ]),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/repos/acme/api/pulls/42/comments/5/replies"))
        .respond_with(ResponseTemplate::new(502))
        .expect(1)
        .mount(&server)
        .await;

    let error = service
        .reply(acme_42(), 5, text("Done."), None)
        .await
        .unwrap_err();
    assert!(
        matches!(
            &error,
            PostError::Unclear {
                arrival: Arrival::Found,
                ..
            }
        ),
        "{error:?}"
    );
}

/// A list cut at the page limit could miss the one looked for: the look
/// says it couldn't check, never "not found".
#[tokio::test]
async fn a_list_too_long_to_check_is_unchecked_never_not_found() {
    let (server, service) = github().await;
    let next = format!("{}{COMMENTS}?per_page=100&page=n", server.uri());
    // Before sending: one page. After: a list that never ends.
    Mock::given(method("GET"))
        .and(path(COMMENTS))
        .respond_with(ok(json!([])))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(COMMENTS))
        .respond_with(
            ok(json!([])).insert_header("link", format!("<{next}>; rel=\"next\"").as_str()),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(COMMENTS))
        .respond_with(ResponseTemplate::new(502))
        .expect(1)
        .mount(&server)
        .await;

    let error = service
        .comment(acme_42(), text("Thanks!"), None)
        .await
        .unwrap_err();
    match error {
        PostError::Unclear {
            arrival: Arrival::Unchecked(why),
            ..
        } => assert!(why.contains("too many comments to check"), "{why}"),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn when_the_list_before_sending_fails_it_sends_and_cant_tell_after() {
    let (server, service) = github().await;
    Mock::given(method("GET"))
        .and(path(REVIEWS))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(REVIEWS))
        .respond_with(ResponseTemplate::new(502))
        .expect(1)
        .mount(&server)
        .await;

    let error = service.submit(changes_requested(), None).await.unwrap_err();
    assert!(
        matches!(
            &error,
            PostError::Unclear {
                arrival: Arrival::Unchecked(_),
                ..
            }
        ),
        "{error:?}"
    );
}
