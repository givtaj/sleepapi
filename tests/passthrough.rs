//! An unmodified HTTP client uses a run as its base URL.
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
};
use serde_json::{Value, json};
use sleepapi::{Config, router};
use tower::ServiceExt;

async fn send(
    app: &Router,
    method: &str,
    uri: &str,
    media: &str,
    body: &str,
) -> (StatusCode, Value) {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header(header::CONTENT_TYPE, media)
                .body(Body::from(body.to_owned()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 32 * 1024).await.unwrap();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, value)
}

async fn create(app: &Router, statuses: &[u16]) -> String {
    let steps: Vec<_> = statuses
        .iter()
        .map(|status| json!({"status_code": status, "duration_ms": 0}))
        .collect();
    let (status, run) = send(
        app,
        "POST",
        "/runs",
        "application/json",
        &json!({ "sequence": steps }).to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    run["run_id"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn any_request_below_the_run_base_url_is_an_attempt() {
    let app = router(Config::default()).unwrap();
    let id = create(&app, &[503, 503, 200]).await;
    let base = format!("/runs/{id}/http/1");
    // The client's own paths, methods, queries and bodies, with no generation field.
    let (status, body) = send(
        &app,
        "GET",
        &format!("{base}/v1/orders?page=2"),
        "text/plain",
        "",
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["operation"], "run");
    assert_eq!(body["attempt"], 1);
    let large = "x".repeat(64 * 1024);
    let (status, _) = send(
        &app,
        "POST",
        &format!("{base}/v1/orders"),
        "application/xml",
        &large,
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let (status, body) = send(&app, "PUT", &base, "application/json", "[1,2,3]").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["attempt"], 3);
    let (status, body) = send(&app, "PATCH", &format!("{base}/x"), "text/plain", "").await;
    assert_eq!(status, StatusCode::CONFLICT, "the sequence is exhausted");
    assert_eq!(body["error"]["reason"], "sequence_exhausted");
}

#[tokio::test]
async fn numeric_generations_are_pinned_and_latest_follows_resets() {
    let app = router(Config::default()).unwrap();
    let id = create(&app, &[500, 200]).await;
    let pinned = format!("/runs/{id}/http/1/ping");
    let latest = format!("/runs/{id}/http/latest/ping");
    assert_eq!(
        send(&app, "DELETE", &pinned, "text/plain", "").await.0,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    assert_eq!(
        send(&app, "GET", &latest, "text/plain", "").await.0,
        StatusCode::OK
    );

    let (status, reset) = send(
        &app,
        "POST",
        &format!("/runs/{id}/reset"),
        "application/json",
        r#"{"generation":1}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(reset["generation"], 2);

    // A stale pinned URL consumes nothing; latest uses generation 2.
    let (status, body) = send(&app, "GET", &pinned, "text/plain", "").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["reason"], "stale_generation");
    let (status, body) = send(&app, "GET", &latest, "text/plain", "").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body["generation"], 2);
    assert_eq!(body["attempt"], 1);
    let (status, _) = send(
        &app,
        "GET",
        &format!("/runs/{id}/http/2/ping"),
        "text/plain",
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn invalid_requests_consume_no_step() {
    let app = router(Config::default()).unwrap();
    let id = create(&app, &[200]).await;
    let (status, error) = send(
        &app,
        "GET",
        &format!("/runs/{id}/http/newest/a"),
        "text/plain",
        "",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(error["simulated"], false);
    // A browser preflight is not an attempt.
    let (status, _) = send(
        &app,
        "OPTIONS",
        &format!("/runs/{id}/http/1/a"),
        "text/plain",
        "",
    )
    .await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    let (status, _) = send(&app, "GET", "/runs/run-404/http/1/a", "text/plain", "").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, run) = send(&app, "GET", &format!("/runs/{id}"), "text/plain", "").await;
    assert_eq!(run["generation_attempts"], 0);
    let (_, receipts) = send(
        &app,
        "GET",
        &format!("/runs/{id}/receipts"),
        "text/plain",
        "",
    )
    .await;
    assert_eq!(receipts["receipts"], json!([]));
}

#[tokio::test]
async fn trailing_slash_and_bare_query_are_attempts() {
    let app = router(Config::default()).unwrap();
    let id = create(&app, &[200, 201, 202]).await;
    for (uri, expected) in [
        (format!("/runs/{id}/http/1/"), StatusCode::OK),
        (format!("/runs/{id}/http/latest/"), StatusCode::CREATED),
        (format!("/runs/{id}/http/1/?x=1"), StatusCode::ACCEPTED),
    ] {
        assert_eq!(
            send(&app, "GET", &uri, "text/plain", "").await.0,
            expected,
            "{uri}"
        );
    }
}
