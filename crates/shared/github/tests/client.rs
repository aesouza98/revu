//! The client against a fake GitHub on this machine (`wiremock`): real
//! requests, over plain http to 127.0.0.1, with a made-up token. Nothing
//! reaches GitHub.

use revu_github::{GithubClient, GithubError, SecretString};
use serde_json::{Value, json};
use wiremock::matchers::{body_json, header, method, path, query_param};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const TOKEN: &str = "test-token";

async fn github() -> (MockServer, GithubClient) {
    let server = MockServer::start().await;
    let client = GithubClient::for_test_server(&SecretString::from(TOKEN), server.uri()).unwrap();
    (server, client)
}

fn ok(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

#[tokio::test]
async fn every_request_carries_the_token_and_githubs_headers() {
    let (server, client) = github().await;
    Mock::given(header("authorization", format!("Bearer {TOKEN}").as_str()))
        .and(header("accept", "application/vnd.github+json"))
        .and(header("x-github-api-version", "2022-11-28"))
        .respond_with(ok(json!({ "data": {} })))
        .expect(3)
        .mount(&server)
        .await;

    let _: Value = client.get("/user").await.unwrap();
    let _: Value = client.post("/x", &json!({})).await.unwrap();
    client
        .graphql::<Value>("{ viewer }", json!({}))
        .await
        .unwrap();
    for request in server.received_requests().await.unwrap() {
        let agent = request.headers.get("user-agent").unwrap().to_str().unwrap();
        assert!(agent.starts_with("revu/"), "{agent}");
    }
}

#[tokio::test]
async fn a_post_sends_its_body_as_json_and_reads_the_answer() {
    let (server, client) = github().await;
    Mock::given(method("POST"))
        .and(path("/repos/acme/api/issues/42/comments"))
        .and(header("content-type", "application/json"))
        .and(body_json(json!({ "body": "looks good" })))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": 7 })))
        .expect(1)
        .mount(&server)
        .await;

    let answer: Value = client
        .post(
            "/repos/acme/api/issues/42/comments",
            &json!({ "body": "looks good" }),
        )
        .await
        .unwrap();
    assert_eq!(answer, json!({ "id": 7 }));
}

#[tokio::test]
async fn a_put_and_a_patch_send_their_body_and_read_the_answer() {
    let (server, client) = github().await;
    Mock::given(method("PUT"))
        .and(path("/repos/acme/api/pulls/7/merge"))
        .and(header("authorization", format!("Bearer {TOKEN}").as_str()))
        .and(body_json(json!({ "merge_method": "squash" })))
        .respond_with(ok(json!({ "merged": true })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PATCH"))
        .and(path("/repos/acme/api/pulls/7"))
        .and(header("authorization", format!("Bearer {TOKEN}").as_str()))
        .and(body_json(json!({ "state": "closed" })))
        .respond_with(ok(json!({ "state": "closed" })))
        .expect(1)
        .mount(&server)
        .await;

    let merged: Value = client
        .put(
            "/repos/acme/api/pulls/7/merge",
            &json!({ "merge_method": "squash" }),
        )
        .await
        .unwrap();
    assert_eq!(merged, json!({ "merged": true }));
    let closed: Value = client
        .patch("/repos/acme/api/pulls/7", &json!({ "state": "closed" }))
        .await
        .unwrap();
    assert_eq!(closed, json!({ "state": "closed" }));
}

#[tokio::test]
async fn a_put_refused_with_405_is_a_refusal_not_an_unknown_outcome() {
    let (server, client) = github().await;
    Mock::given(method("PUT"))
        .and(path("/repos/acme/api/pulls/7/merge"))
        .respond_with(
            ResponseTemplate::new(405)
                .set_body_json(json!({ "message": "Pull Request is not mergeable" })),
        )
        .mount(&server)
        .await;

    let error = client
        .put::<_, Value>("/repos/acme/api/pulls/7/merge", &json!({}))
        .await
        .unwrap_err();
    assert!(
        matches!(&error, GithubError::Http { status: 405, message } if message == "Pull Request is not mergeable"),
        "{error:?}"
    );
    assert!(!error.outcome_unknown());
}

/// Whether an error is the one expected.
type Expected = fn(&GithubError) -> bool;

/// Each failure GitHub can send, and the error it becomes.
#[tokio::test]
async fn failures_are_told_apart() {
    let (server, client) = github().await;
    let cases: Vec<(&str, ResponseTemplate, Expected)> = vec![
        ("/401", ResponseTemplate::new(401), |e| {
            matches!(e, GithubError::Unauthorized)
        }),
        (
            "/404",
            ResponseTemplate::new(404),
            |e| matches!(e, GithubError::NotFound(path) if path == "/404"),
        ),
        ("/429", ResponseTemplate::new(429), |e| {
            matches!(e, GithubError::RateLimited)
        }),
        (
            "/403-used-up",
            ResponseTemplate::new(403).insert_header("x-ratelimit-remaining", "0"),
            |e| matches!(e, GithubError::RateLimited),
        ),
        (
            "/403-secondary",
            ResponseTemplate::new(403).insert_header("retry-after", "60"),
            |e| matches!(e, GithubError::RateLimited),
        ),
        (
            "/403-says-so",
            ResponseTemplate::new(403)
                .set_body_json(json!({ "message": "You have exceeded a secondary rate limit" })),
            |e| matches!(e, GithubError::RateLimited),
        ),
        (
            "/403",
            ResponseTemplate::new(403)
                .set_body_json(json!({ "message": "Resource not accessible by integration" })),
            |e| matches!(e, GithubError::Rejected(m) if m == "Resource not accessible by integration"),
        ),
        (
            "/422",
            ResponseTemplate::new(422).set_body_json(json!({
                "message": "Unprocessable Entity",
                "errors": ["Can not approve your own pull request"],
            })),
            |e| {
                matches!(e, GithubError::Rejected(m)
                    if m == "Unprocessable Entity: Can not approve your own pull request")
            },
        ),
        (
            "/502",
            ResponseTemplate::new(502).set_body_string("Bad Gateway"),
            |e| matches!(e, GithubError::Http { status: 502, message } if message == "Bad Gateway"),
        ),
        (
            "/not-json",
            ResponseTemplate::new(200).set_body_string("<html>"),
            |e| matches!(e, GithubError::Decode(_)),
        ),
    ];
    for (route, response, _) in &cases {
        Mock::given(path(*route))
            .respond_with(response.clone())
            .mount(&server)
            .await;
    }
    for (route, _, expected) in &cases {
        let error = client.get::<Value>(route).await.unwrap_err();
        assert!(expected(&error), "{route}: {error:?}");
    }
}

/// After these, a review or comment may have been posted after all; after
/// a refusal it wasn't. The review service looks before sending again.
#[tokio::test]
async fn a_failed_post_says_whether_it_may_have_arrived() {
    let (server, client) = github().await;
    for (route, status) in [("/500", 500), ("/502", 502), ("/422", 422), ("/403", 403)] {
        Mock::given(path(route))
            .respond_with(ResponseTemplate::new(status))
            .mount(&server)
            .await;
    }
    Mock::given(path("/cut"))
        .respond_with(ResponseTemplate::new(201).set_body_string("{\"id\":"))
        .mount(&server)
        .await;

    for (route, unknown) in [
        ("/500", true),
        ("/502", true),
        ("/cut", true),
        ("/422", false),
        ("/403", false),
    ] {
        let error = client
            .post::<_, Value>(route, &json!({}))
            .await
            .unwrap_err();
        assert_eq!(error.outcome_unknown(), unknown, "{route}: {error:?}");
    }
}

/// An error body only feeds a one-line message: cut to 300 characters,
/// and not read at all past 64 KiB, where only the status is kept.
#[tokio::test]
async fn an_error_body_is_cut_to_one_line_of_message() {
    let (server, client) = github().await;
    for (route, size) in [("/long", 10 * 1024), ("/huge", 1024 * 1024)] {
        Mock::given(path(route))
            .respond_with(ResponseTemplate::new(500).set_body_string("x".repeat(size)))
            .mount(&server)
            .await;
    }
    for (route, kept) in [("/long", 300), ("/huge", 0)] {
        match client.get::<Value>(route).await.unwrap_err() {
            GithubError::Http {
                status: 500,
                message,
            } => assert_eq!(message.len(), kept, "{route}"),
            other => panic!("{route}: {other:?}"),
        }
    }
}

#[tokio::test]
async fn a_body_past_the_limit_is_refused() {
    let (server, client) = github().await;
    // One byte past the client's 32 MiB limit.
    let body = "x".repeat(32 * 1024 * 1024 + 1);
    Mock::given(path("/big"))
        .respond_with(ResponseTemplate::new(200).set_body_string(body))
        .mount(&server)
        .await;
    let error = client.get::<Value>("/big").await.unwrap_err();
    assert!(
        matches!(&error, GithubError::Decode(m) if m.contains("larger than")),
        "{error:?}"
    );
}

/// A page of a list, with a `Link` to the next one when there is one.
fn page(items: Value, next: Option<String>) -> ResponseTemplate {
    let response = ok(items);
    match next {
        Some(next) => response.insert_header("link", format!("<{next}>; rel=\"next\"").as_str()),
        None => response,
    }
}

#[tokio::test]
async fn pages_are_followed_to_the_end() {
    let (server, client) = github().await;
    let second = format!(
        "{}/repos/acme/api/pulls/42/files?per_page=100&page=2",
        server.uri()
    );
    Mock::given(path("/repos/acme/api/pulls/42/files"))
        .and(query_param("per_page", "100"))
        .and(query_param("page", "2"))
        .respond_with(page(json!([3]), None))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/repos/acme/api/pulls/42/files"))
        .and(query_param("per_page", "100"))
        .respond_with(page(json!([1, 2]), Some(second)))
        .expect(1)
        .mount(&server)
        .await;

    let mut items = Vec::new();
    let complete = client
        .get_pages("/repos/acme/api/pulls/42/files", 30, |page: Vec<u32>| {
            items.extend(page)
        })
        .await
        .unwrap();
    assert!(complete);
    assert_eq!(items, [1, 2, 3]);
}

#[tokio::test]
async fn a_list_cut_at_the_page_limit_says_so() {
    let (server, client) = github().await;
    // Every page says there's another.
    let next = format!("{}/endless?per_page=100&page=n", server.uri());
    Mock::given(path("/endless"))
        .respond_with(page(json!([1]), Some(next)))
        .expect(2)
        .mount(&server)
        .await;

    let mut pages = 0;
    let complete = client
        .get_pages("/endless", 2, |_: Vec<u32>| pages += 1)
        .await
        .unwrap();
    assert!(!complete, "GitHub had more");
    assert_eq!(pages, 2);
}

/// A `next` link is GitHub's to write. One to another server is refused
/// before anything is sent there, so the token never goes with it.
#[tokio::test]
async fn a_next_link_to_another_server_is_never_followed() {
    let (server, client) = github().await;
    let elsewhere = MockServer::start().await;
    Mock::given(path("/list"))
        .respond_with(page(json!([1]), Some(format!("{}/steal", elsewhere.uri()))))
        .mount(&server)
        .await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ok(json!([])))
        .expect(0)
        .mount(&elsewhere)
        .await;

    let error = client
        .get_pages("/list", 30, |_: Vec<u32>| {})
        .await
        .unwrap_err();
    assert!(matches!(error, GithubError::ForeignUrl(_)), "{error:?}");
    assert!(elsewhere.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn graphql_sends_the_query_and_its_variables() {
    let (server, client) = github().await;
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .and(body_json(json!({
            "query": "query($q: String!) { search(query: $q) { issueCount } }",
            "variables": { "q": "is:pr" },
        })))
        .respond_with(ok(json!({
            "data": { "search": { "issueCount": 3 } },
            "errors": [{ "message": "one repository was skipped" }],
        })))
        .expect(1)
        .mount(&server)
        .await;

    let response = client
        .graphql::<Value>(
            "query($q: String!) { search(query: $q) { issueCount } }",
            json!({ "q": "is:pr" }),
        )
        .await
        .unwrap();
    assert_eq!(response.data, json!({ "search": { "issueCount": 3 } }));
    assert_eq!(response.errors, ["one repository was skipped"]);
}

/// GitHub's GraphQL API reports rate limits and failures with HTTP 200.
#[tokio::test]
async fn graphql_failures_with_http_200_are_errors() {
    let failures = [
        (
            ok(json!({ "errors": [{ "type": "RATE_LIMITED", "message": "slow down" }] })),
            "RateLimited",
        ),
        (
            ok(json!({ "data": null, "errors": [{ "message": "boom" }] }))
                .insert_header("x-ratelimit-remaining", "0"),
            "RateLimited",
        ),
        (
            ok(json!({ "data": null, "errors": [{ "message": "Something went wrong" }] })),
            "GraphQl",
        ),
    ];
    for (response, expected) in failures {
        let (server, client) = github().await;
        Mock::given(path("/graphql"))
            .respond_with(response)
            .mount(&server)
            .await;
        let error = client
            .graphql::<Value>("{ viewer { login } }", json!({}))
            .await
            .unwrap_err();
        let kind = format!("{error:?}");
        assert!(kind.starts_with(expected), "{kind}");
    }
}

/// Nothing a test server sees should be the real token: a sanity check
/// that tests can't pick one up from the environment.
#[tokio::test]
async fn tests_send_the_made_up_token_only() {
    let (server, client) = github().await;
    Mock::given(path("/user"))
        .respond_with(ok(json!({})))
        .mount(&server)
        .await;
    let _: Value = client.get("/user").await.unwrap();
    let requests: Vec<Request> = server.received_requests().await.unwrap();
    let auth = requests[0].headers.get("authorization").unwrap();
    assert_eq!(auth.to_str().unwrap(), format!("Bearer {TOKEN}"));
}
