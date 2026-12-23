//! Runs created at startup from `SLEEPAPI_RUNS_FILE`.
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
};
use serde_json::{Value, json};
use sleepapi::{Config, router};
use tower::ServiceExt;

/// A runs file that is deleted when the test ends.
struct RunsFile(PathBuf);

impl RunsFile {
    fn new(contents: impl AsRef<[u8]>) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "sleepapi-runs-{}-{}.json",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::write(&path, contents).unwrap();
        Self(path)
    }

    fn json(value: Value) -> Self {
        Self::new(value.to_string())
    }
}

impl Drop for RunsFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn load(path: &Path) -> std::io::Result<Router> {
    router(Config {
        runs_file: Some(path.to_owned()),
        ..Config::default()
    })
}

fn load_error(value: Value) -> String {
    let file = RunsFile::json(value);
    let Err(error) = load(&file.0) else {
        panic!("the runs file loaded")
    };
    let prefix = format!("invalid SLEEPAPI_RUNS_FILE {}: ", file.0.display());
    error
        .to_string()
        .strip_prefix(&prefix)
        .unwrap_or_else(|| panic!("{error}"))
        .to_owned()
}

async fn call(app: &Router, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut request = Request::builder().method(method).uri(path);
    if body.is_some() {
        request = request.header(header::CONTENT_TYPE, "application/json");
    }
    let body = body.map_or_else(Body::empty, |body| Body::from(body.to_string()));
    let response = app
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, value)
}

fn step(status_code: u16) -> Value {
    json!({"status_code": status_code, "duration_ms": 0})
}

#[tokio::test(start_paused = true)]
async fn prepared_runs_use_their_ids_and_last_until_deleted() {
    let file = RunsFile::json(json!({"runs": [
        {"run_id": "welcome-email", "sequence": [step(503), step(202)]},
        {"run_id": "Orders_v2.retry", "sequence": [step(200)]},
    ]}));
    let app = load(&file.0).unwrap();

    let (status, summary) = call(&app, "GET", "/runs/welcome-email", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(summary["generation"], 1);
    assert_eq!(summary["ttl_ms"], Value::Null);
    assert_eq!(summary["expires_in_ms"], Value::Null);
    assert_eq!(summary["sequence"][0]["method"], "tokio_sleep");
    let (_, runs) = call(&app, "GET", "/runs", None).await;
    assert_eq!(runs["active_runs"], 2);

    // Far beyond the longest HTTP-created lifetime.
    tokio::time::advance(Duration::from_secs(24 * 3600)).await;
    let base = "/runs/welcome-email/http/latest/v1/send";
    assert_eq!(
        call(&app, "POST", base, None).await.0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(call(&app, "POST", base, None).await.0, StatusCode::ACCEPTED);
    assert_eq!(call(&app, "POST", base, None).await.0, StatusCode::CONFLICT);

    // A reset starts the same sequence again at the same URL.
    let (status, summary) = call(
        &app,
        "POST",
        "/runs/welcome-email/reset",
        Some(json!({"generation": 1})),
    )
    .await;
    assert_eq!(
        (status, summary["generation"].clone()),
        (StatusCode::OK, json!(2))
    );
    assert_eq!(
        call(&app, "POST", base, None).await.0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    let (_, receipts) = call(&app, "GET", "/runs/welcome-email/receipts", None).await;
    assert_eq!(receipts["generation"], 2);
    assert_eq!(receipts["receipts"].as_array().unwrap().len(), 1);

    let (status, attempt) = call(
        &app,
        "POST",
        "/runs/Orders_v2.retry/attempts",
        Some(json!({"generation": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(attempt["run_id"], "Orders_v2.retry");

    // HTTP-created runs keep their own identifiers and lifetime.
    let (status, created) = call(
        &app,
        "POST",
        "/runs",
        Some(json!({"sequence": [step(200)]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let number = created["run_id"].as_str().unwrap().strip_prefix("run-");
    assert!(number.is_some_and(|number| number.bytes().all(|byte| byte.is_ascii_digit())));
    assert_eq!(created["ttl_ms"], 300_000);
    assert_eq!(created["expires_in_ms"], 300_000);

    assert_eq!(
        call(&app, "DELETE", "/runs/welcome-email", None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&app, "GET", "/runs/welcome-email", None).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test(start_paused = true)]
async fn a_prepared_ttl_counts_from_startup() {
    let file = RunsFile::json(json!({"runs": [
        {"run_id": "short", "sequence": [step(200)], "ttl_ms": 1000},
    ]}));
    let app = load(&file.0).unwrap();
    let (_, summary) = call(&app, "GET", "/runs/short", None).await;
    assert_eq!(
        (summary["ttl_ms"].clone(), summary["expires_in_ms"].clone()),
        (json!(1000), json!(1000))
    );
    tokio::time::advance(Duration::from_millis(1000)).await;
    assert_eq!(
        call(&app, "GET", "/runs/short", None).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn prepared_runs_count_toward_the_run_limit() {
    let runs: Vec<_> = (0..64)
        .map(|index| json!({"run_id": format!("prepared-{index}"), "sequence": [step(200)]}))
        .collect();
    let file = RunsFile::json(json!({ "runs": runs }));
    let app = load(&file.0).unwrap();
    let (status, _) = call(
        &app,
        "POST",
        "/runs",
        Some(json!({"sequence": [step(200)]})),
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);

    let mut runs = runs;
    runs.push(json!({"run_id": "one-too-many", "sequence": [step(200)]}));
    assert_eq!(
        load_error(json!({ "runs": runs })),
        "the file has 65 runs; the limit is 64"
    );
}

#[tokio::test]
async fn an_empty_list_creates_no_runs() {
    let file = RunsFile::json(json!({"runs": []}));
    let (_, runs) = call(&load(&file.0).unwrap(), "GET", "/runs", None).await;
    assert_eq!(runs["active_runs"], 0);
}

#[tokio::test]
async fn a_utf8_byte_order_mark_is_accepted() {
    let file = RunsFile::new(
        b"\xEF\xBB\xBF{\"runs\":[{\"run_id\":\"bom\",\"sequence\":[{\"status_code\":200}]}]}",
    );
    let app = load(&file.0).unwrap();
    assert_eq!(call(&app, "GET", "/runs/bom", None).await.0, StatusCode::OK);
}

#[test]
fn invalid_runs_files_name_the_problem() {
    let one = |run: Value| json!({"runs": [run]});
    for (file, expected) in [
        (
            json!([]),
            "invalid type: sequence, expected a JSON object at line 1 column 2",
        ),
        (json!({}), "missing field `runs` at line 1 column 2"),
        (
            json!({"runs": [], "version": 1}),
            "unknown field `version`, expected `runs` at line 1 column 20",
        ),
        (
            one(json!({"run_id": "a", "sequence": [step(200)], "ttl": 1})),
            "unknown field `ttl`, expected one of `run_id`, `sequence`, `ttl_ms` at line 1 column 77",
        ),
        (
            one(json!({"run_id": "a", "sequence": [{"status_code": 200, "duraton_ms": 0}]})),
            "unknown field `duraton_ms`, expected one of `status_code`, `duration_ms`, `method`, `fixture`, `fault` at line 1 column 48",
        ),
        (
            one(json!({"sequence": [step(200)]})),
            "missing field `run_id` at line 1 column 59",
        ),
        (
            one(json!({"run_id": "", "sequence": [step(200)]})),
            "runs[0]: run_id \"\" must be 1 to 64 letters, digits, '-', '_' or '.', starting with a letter or digit",
        ),
        (
            one(json!({"run_id": "-a", "sequence": [step(200)]})),
            "runs[0]: run_id \"-a\" must be 1 to 64 letters, digits, '-', '_' or '.', starting with a letter or digit",
        ),
        (
            one(json!({"run_id": "a/b", "sequence": [step(200)]})),
            "runs[0]: run_id \"a/b\" must be 1 to 64 letters, digits, '-', '_' or '.', starting with a letter or digit",
        ),
        (
            one(json!({"run_id": "x".repeat(65), "sequence": [step(200)]})),
            &format!(
                "runs[0]: run_id \"{}\" must be 1 to 64 letters, digits, '-', '_' or '.', starting with a letter or digit",
                "x".repeat(65)
            ),
        ),
        (
            one(json!({"run_id": "run-7", "sequence": [step(200)]})),
            "runs[0]: run_id \"run-7\" has the form SleepAPI uses for runs created with POST /runs; choose another name",
        ),
        (
            json!({"runs": [
                {"run_id": "a", "sequence": [step(200)]},
                {"run_id": "a", "sequence": [step(200)]},
            ]}),
            "runs[1]: run_id \"a\" appears more than once",
        ),
        (
            one(json!({"run_id": "a", "sequence": []})),
            "runs[0] \"a\": sequence must contain 1..=64 steps",
        ),
        (
            one(json!({"run_id": "a", "sequence": [step(200)], "ttl_ms": 0})),
            "runs[0] \"a\": ttl_ms must be in 1..=3600000",
        ),
        (
            one(json!({"run_id": "a", "sequence": [step(200), step(204)]})),
            "runs[0] \"a\": sequence[1]: status_code 204 cannot carry the JSON simulation response",
        ),
        (
            one(json!({"run_id": "a", "sequence": [{"status_code": 200, "duration_ms": 30_001}]})),
            "runs[0] \"a\": sequence[0]: duration_ms must be in 0..=30000",
        ),
        (
            one(json!({"run_id": "a", "sequence": [
                {"status_code": 503, "fault": {"type": "accept_then_drop"}},
            ]})),
            "runs[0] \"a\": sequence[0]: accept_then_drop requires a supported 2xx status_code",
        ),
    ] {
        assert_eq!(load_error(file), expected);
    }
}

#[test]
fn unreadable_runs_files_explain_the_usual_docker_causes() {
    let missing = std::env::temp_dir().join("sleepapi-runs-file-that-does-not-exist.json");
    let error = load(&missing).err().unwrap().to_string();
    assert!(
        error.starts_with(&format!(
            "cannot read SLEEPAPI_RUNS_FILE {}: ",
            missing.display()
        )),
        "{error}"
    );
    assert!(
        error.ends_with("set SLEEPAPI_RUNS_FILE to its path inside the container."),
        "{error}"
    );

    #[cfg(unix)]
    {
        let error = load(&std::env::temp_dir()).err().unwrap().to_string();
        assert!(
            error.ends_with("the host path in the bind mount does not exist."),
            "{error}"
        );
    }

    let file = RunsFile::new(vec![b' '; 1024 * 1024 + 1]);
    let error = load(&file.0).err().unwrap().to_string();
    assert!(
        error.ends_with(": the file is larger than 1 MiB"),
        "{error}"
    );
}

#[test]
fn the_documented_example_file_loads() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/prepared-runs/runs.json");
    load(&example).map(drop).unwrap();
}

#[test]
fn the_server_prints_startup_errors_as_sentences() {
    let file = RunsFile::json(json!({"runs": [{"run_id": "run-1", "sequence": [step(200)]}]}));
    let output = Command::new(env!("CARGO_BIN_EXE_sleepapi"))
        .env("SLEEPAPI_ADDR", "127.0.0.1:0")
        .env("SLEEPAPI_RUNS_FILE", &file.0)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        format!(
            "sleepapi: invalid SLEEPAPI_RUNS_FILE {}: runs[0]: run_id \"run-1\" has the form SleepAPI uses for runs created with POST /runs; choose another name\n",
            file.0.display()
        )
    );

    let output = Command::new(env!("CARGO_BIN_EXE_sleepapi"))
        .env("SLEEPAPI_MAX_IN_FLIGHT", "0")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "sleepapi: SLEEPAPI_MAX_IN_FLIGHT must be in 1..=1024\n"
    );
}
