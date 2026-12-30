//! A retry with the same `Idempotency-Key`, sent over a real connection.
use std::{io, net::SocketAddr, time::Duration};

use serde_json::{Value, json};
use sleepapi::{
    Config, router,
    transport::{FaultConnection, FaultListener},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinHandle,
    time::{sleep, timeout},
};

const KEY: &str = "order-12/receipt";

struct Server {
    address: SocketAddr,
    task: JoinHandle<io::Result<()>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Server {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let app = router(Config::default()).unwrap();
        let task = tokio::spawn(async move {
            axum::serve(
                FaultListener::new(listener),
                app.into_make_service_with_connect_info::<FaultConnection>(),
            )
            .await
        });
        Self { address, task }
    }

    /// The status and body, or `None` when the connection ends without an answer.
    async fn request(
        &self,
        method: &str,
        path: &str,
        key: Option<&str>,
        body: &str,
    ) -> Option<(u16, String)> {
        let key = key.map_or_else(String::new, |key| format!("Idempotency-Key: {key}\r\n"));
        let media = if path.contains("/twilio/") {
            "application/x-www-form-urlencoded"
        } else {
            "application/json"
        };
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n{key}Content-Type: {media}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let response = timeout(Duration::from_secs(5), async {
            let mut stream = TcpStream::connect(self.address).await.unwrap();
            stream.write_all(request.as_bytes()).await.unwrap();
            let mut response = Vec::new();
            match stream.read_to_end(&mut response).await {
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::ConnectionReset => {}
                Err(error) => panic!("read failed: {error}"),
            }
            String::from_utf8(response).unwrap()
        })
        .await
        .expect("HTTP exchange did not terminate");
        let (head, body) = response.split_once("\r\n\r\n")?;
        let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
        Some((status, body.into()))
    }

    async fn create(&self, sequence: Value) -> String {
        let body = json!({ "sequence": sequence }).to_string();
        let (status, run) = self.request("POST", "/runs", None, &body).await.unwrap();
        assert_eq!(status, 201, "{run}");
        let run: Value = serde_json::from_str(&run).unwrap();
        format!("/runs/{}", run["run_id"].as_str().unwrap())
    }

    /// One send through the Resend route.
    async fn send(&self, run: &str, key: Option<&str>, email: &Value) -> Option<(u16, Value)> {
        let path = format!("{run}/providers/latest/resend/emails");
        let (status, body) = self.request("POST", &path, key, &email.to_string()).await?;
        Some((status, serde_json::from_str(&body).unwrap()))
    }

    /// Waits until the run's first receipt has this outcome.
    async fn first_outcome(&self, run: &str, outcome: &str) {
        timeout(Duration::from_secs(5), async {
            while self
                .list(run, "receipts")
                .await
                .first()
                .is_none_or(|receipt| receipt["outcome"] != outcome)
            {
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the first receipt did not get the outcome");
    }

    /// The `messages` or the `receipts` of a run.
    async fn list(&self, run: &str, name: &str) -> Vec<Value> {
        let (status, body) = self
            .request("GET", &format!("{run}/{name}"), None, "")
            .await
            .unwrap();
        assert_eq!(status, 200, "{body}");
        let mut snapshot: Value = serde_json::from_str(&body).unwrap();
        serde_json::from_value(snapshot[name].take()).unwrap()
    }
}

fn email() -> Value {
    json!({"from":"sender@example.test","to":"reader@example.test","subject":"Receipt","text":"Order #12"})
}

/// A success that answers with `id`.
fn accept(id: &str) -> Value {
    json!({"status_code":200,"duration_ms":0,"fixture":{"body":json!({ "id": id }).to_string()}})
}

/// A success that answers with `id`, and whose reply is lost.
fn lose(id: &str) -> Value {
    let mut step = accept(id);
    step["fault"] = json!({"type":"accept_then_drop"});
    step
}

#[tokio::test]
async fn without_a_key_the_retry_is_a_second_email() {
    let server = Server::start().await;
    let run = server
        .create(json!([lose("email-1"), accept("email-2")]))
        .await;
    assert_eq!(server.send(&run, None, &email()).await, None);
    assert_eq!(
        server.send(&run, None, &email()).await,
        Some((200, json!({"id":"email-2"})))
    );
    let messages = server.list(&run, "messages").await;
    assert_eq!(messages.len(), 2);
    for entry in messages.iter().chain(&server.list(&run, "receipts").await) {
        assert!(
            entry.get("idempotency_key_first_used_by").is_none(),
            "{entry}"
        );
        assert!(entry.get("replays_attempt").is_none(), "{entry}");
    }
}

#[tokio::test]
async fn with_the_same_key_the_retry_gets_the_first_answer() {
    let server = Server::start().await;
    let run = server
        .create(json!([lose("email-1"), accept("email-2")]))
        .await;
    assert_eq!(server.send(&run, Some(KEY), &email()).await, None);
    assert_eq!(
        server.send(&run, Some(KEY), &email()).await,
        Some((200, json!({"id":"email-1"})))
    );
    for name in ["messages", "receipts"] {
        let entries = server.list(&run, name).await;
        assert_eq!(entries.len(), 2);
        for entry in &entries {
            assert_eq!(entry["idempotency_key_first_used_by"], 1, "{entry}");
        }
        assert!(entries[0].get("replays_attempt").is_none());
        assert_eq!(entries[1]["replays_attempt"], 1);
    }
}

fn fail(status: u16) -> Value {
    json!({"status_code":status,"duration_ms":0,"fixture":{"body":"{}"}})
}

fn slow(id: &str, duration_ms: u64) -> Value {
    let mut step = accept(id);
    step["duration_ms"] = json!(duration_ms);
    step
}

fn changed(field: &str, value: Value) -> Value {
    let mut email = email();
    email[field] = value;
    email
}

fn answer(id: &str) -> Option<(u16, Value)> {
    Some((200, json!({ "id": id })))
}

#[track_caller]
fn assert_error(answer: Option<(u16, Value)>, status: u16, name: &str) {
    let (code, body) = answer.expect("an answer");
    assert_eq!(code, status);
    assert_eq!(body["statusCode"], status);
    assert_eq!(body["name"], name);
    assert!(body["message"].is_string());
}

/// One field of every entry, `null` where it is absent.
fn column(entries: &[Value], field: &str) -> Value {
    entries.iter().map(|entry| entry[field].clone()).collect()
}

#[tokio::test]
async fn the_same_key_with_another_body_is_refused() {
    let server = Server::start().await;
    // A refusal is not a success, so the last step does not lose it.
    let run = server
        .create(json!([
            accept("email-1"),
            accept("email-2"),
            lose("email-3")
        ]))
        .await;
    let tagged = |value: &str| changed("tags", json!([{"name":"kind","value":value}]));
    assert_eq!(
        server.send(&run, Some(KEY), &tagged("receipt")).await,
        answer("email-1")
    );
    let mut other_text = tagged("receipt");
    other_text["text"] = json!("Order #13");
    for email in [other_text, tagged("invoice")] {
        assert_error(
            server.send(&run, Some(KEY), &email).await,
            409,
            "invalid_idempotent_request",
        );
    }
    let messages = server.list(&run, "messages").await;
    assert_eq!(column(&messages, "status"), json!([200, 409, 409]));
    assert_eq!(
        column(&messages, "replays_attempt"),
        json!([null, null, null])
    );
    let receipts = server.list(&run, "receipts").await;
    assert_eq!(
        column(&receipts, "selected_status_code"),
        json!([200, 409, 409])
    );
    assert_eq!(
        column(&receipts, "outcome"),
        json!(["completed", "completed", "completed"])
    );
}

#[tokio::test]
async fn the_order_of_the_fields_does_not_matter() {
    let server = Server::start().await;
    let run = server
        .create(json!([accept("email-1"), accept("email-2")]))
        .await;
    let path = format!("{run}/providers/1/resend/emails");
    for body in [
        r#"{"from":"a@example.test","to":"b@example.test","subject":"s","text":"t","tags":[{"name":"n","value":"v"}]}"#,
        r#"{ "tags": [{"value":"v","name":"n"}], "text":"t", "subject":"s", "to":"b@example.test", "from":"a@example.test" }"#,
    ] {
        assert_eq!(
            server.request("POST", &path, Some(KEY), body).await,
            Some((200, r#"{"id":"email-1"}"#.into()))
        );
    }
}

#[tokio::test]
async fn a_repeat_without_a_fixture_gets_the_first_attempts_json_and_status() {
    let server = Server::start().await;
    let run = server
        .create(json!([{"status_code":201,"duration_ms":5}, {"status_code":200,"duration_ms":0}]))
        .await;
    let first = server.send(&run, Some(KEY), &email()).await;
    let (status, body) = first.clone().unwrap();
    assert_eq!((status, &body["attempt"]), (201, &json!(1)));
    assert_eq!(server.send(&run, Some(KEY), &email()).await, first);
    // The lists keep the status of the repeat's own step.
    let messages = server.list(&run, "messages").await;
    assert_eq!(column(&messages, "status"), json!([201, 200]));
    assert_eq!(column(&messages, "replays_attempt"), json!([null, 1]));
}

#[tokio::test]
async fn the_same_key_is_refused_while_the_first_send_is_running() {
    let server = Server::start().await;
    let run = server
        .create(json!([
            slow("email-1", 1000),
            accept("email-2"),
            accept("email-3")
        ]))
        .await;
    let email = email();
    let (first, second) = tokio::join!(server.send(&run, Some(KEY), &email), async {
        server.first_outcome(&run, "pending").await;
        server.send(&run, Some(KEY), &email).await
    });
    assert_eq!(first, answer("email-1"));
    assert_error(second, 409, "concurrent_idempotent_requests");
    assert_eq!(
        server.send(&run, Some(KEY), &email).await,
        answer("email-1")
    );
}

#[tokio::test]
async fn a_failure_does_not_use_up_the_key() {
    let server = Server::start().await;
    let run = server.create(json!([fail(429), accept("email-2")])).await;
    let (status, _) = server.send(&run, Some(KEY), &email()).await.unwrap();
    assert_eq!(status, 429);
    // Nothing was sent, so another text is fine too.
    let other = changed("text", json!("Order #13"));
    assert_eq!(
        server.send(&run, Some(KEY), &other).await,
        answer("email-2")
    );
    let receipts = server.list(&run, "receipts").await;
    assert_eq!(
        column(&receipts, "idempotency_key_first_used_by"),
        json!([1, 1])
    );
    assert_eq!(column(&receipts, "replays_attempt"), json!([null, null]));
}

#[tokio::test]
async fn a_failure_between_the_two_sends_happens_as_written() {
    let server = Server::start().await;
    let run = server
        .create(json!([lose("email-1"), fail(503), accept("email-3")]))
        .await;
    assert_eq!(server.send(&run, Some(KEY), &email()).await, None);
    let (status, _) = server.send(&run, Some(KEY), &email()).await.unwrap();
    assert_eq!(status, 503);
    assert_eq!(
        server.send(&run, Some(KEY), &email()).await,
        answer("email-1")
    );
}

#[tokio::test]
async fn a_repeat_whose_reply_is_lost_accepts_no_new_email() {
    let server = Server::start().await;
    let run = server
        .create(json!([lose("email-1"), lose("email-2"), accept("email-3")]))
        .await;
    for expected in [None, None, answer("email-1")] {
        assert_eq!(server.send(&run, Some(KEY), &email()).await, expected);
    }
    let receipts = server.list(&run, "receipts").await;
    assert_eq!(
        column(&receipts, "provider_accepted"),
        json!([true, false, null])
    );
    assert_eq!(column(&receipts, "replays_attempt"), json!([null, 1, 1]));
}

#[tokio::test]
async fn a_slow_success_counts_as_sent_when_the_client_gives_up() {
    let server = Server::start().await;
    let run = server
        .create(json!([slow("email-1", 20_000), accept("email-2")]))
        .await;
    let email = email();
    tokio::select! {
        answer = server.send(&run, Some(KEY), &email) => panic!("{answer:?}"),
        () = server.first_outcome(&run, "pending") => {}
    }
    server.first_outcome(&run, "handler_cancelled").await;
    assert_eq!(
        server.send(&run, Some(KEY), &email).await,
        answer("email-1")
    );
    let messages = server.list(&run, "messages").await;
    assert_eq!(column(&messages, "replays_attempt"), json!([null, 1]));
}

#[tokio::test]
async fn a_repeat_on_a_step_that_cuts_its_answer_gets_that_steps_text() {
    let server = Server::start().await;
    let mut cut = accept("email-2");
    cut["fault"] = json!({"type":"truncated_response","after_bytes":14});
    let run = server.create(json!([accept("email-1"), cut])).await;
    assert_eq!(
        server.send(&run, Some(KEY), &email()).await,
        answer("email-1")
    );
    let path = format!("{run}/providers/1/resend/emails");
    assert_eq!(
        server
            .request("POST", &path, Some(KEY), &email().to_string())
            .await,
        Some((200, r#"{"id":"email-2"#.into()))
    );
    let receipts = server.list(&run, "receipts").await;
    assert_eq!(column(&receipts, "replays_attempt"), json!([null, 1]));
}

#[tokio::test]
async fn an_empty_or_too_long_key_uses_no_step() {
    let server = Server::start().await;
    let run = server.create(json!([accept("email-1")])).await;
    for key in ["", &"k".repeat(257)] {
        assert_error(
            server.send(&run, Some(key), &email()).await,
            400,
            "invalid_idempotency_key",
        );
    }
    assert!(server.list(&run, "receipts").await.is_empty());
    assert_eq!(
        server.send(&run, Some(&"k".repeat(256)), &email()).await,
        answer("email-1")
    );
}

#[tokio::test]
async fn a_key_is_new_after_a_reset_and_in_another_run() {
    let server = Server::start().await;
    let sequence = json!([accept("email-1"), accept("email-2")]);
    let run = server.create(sequence.clone()).await;
    let other_run = server.create(sequence).await;
    assert_eq!(
        server.send(&run, Some(KEY), &email()).await,
        answer("email-1")
    );
    let reset = server
        .request("POST", &format!("{run}/reset"), None, r#"{"generation":1}"#)
        .await;
    assert_eq!(reset.unwrap().0, 200);
    // A key that was kept would refuse the changed text.
    let changed = changed("text", json!("Order #13"));
    for run in [&run, &other_run] {
        assert_eq!(
            server.send(run, Some(KEY), &changed).await,
            answer("email-1")
        );
        let receipts = server.list(run, "receipts").await;
        assert_eq!(column(&receipts, "replays_attempt"), json!([null]));
    }
}

#[tokio::test]
async fn the_first_answer_outlives_its_receipt() {
    let server = Server::start().await;
    let mut sequence = vec![accept("email-1")];
    sequence.extend((2..=34).map(|number| accept(&format!("email-{number}"))));
    let run = server.create(json!(sequence)).await;
    assert_eq!(
        server.send(&run, Some(KEY), &email()).await,
        answer("email-1")
    );
    for number in 2..=33 {
        assert_eq!(
            server.send(&run, None, &email()).await,
            answer(&format!("email-{number}"))
        );
    }
    assert_eq!(
        server.send(&run, Some(KEY), &email()).await,
        answer("email-1")
    );
    let receipts = server.list(&run, "receipts").await;
    assert_eq!(receipts[0]["attempt"], 3);
    assert_eq!(receipts[31]["idempotency_key_first_used_by"], 1);
    assert_eq!(receipts[31]["replays_attempt"], 1);
}

#[tokio::test]
async fn a_send_after_the_last_step_is_listed_with_its_key() {
    let server = Server::start().await;
    let run = server.create(json!([accept("email-1")])).await;
    for key in [KEY, KEY, "order-13/receipt", "order-13/receipt"] {
        server.send(&run, Some(key), &email()).await;
    }
    let messages = server.list(&run, "messages").await;
    assert_eq!(column(&messages, "status"), json!([200, 409, 409, 409]));
    assert_eq!(
        column(&messages, "idempotency_key_first_used_by"),
        json!([1, 1, 3, 3])
    );
    assert_eq!(
        column(&messages, "replays_attempt"),
        json!([null, null, null, null])
    );
}

#[tokio::test]
async fn other_routes_only_record_the_key() {
    let server = Server::start().await;
    let ids: Vec<_> = (1..=7).map(|number| format!("answer-{number}")).collect();
    let sequence: Vec<_> = ids.iter().map(|id| accept(id)).collect();
    let run = server.create(json!(sequence)).await;
    let form = "From=%2B1000&To=%2B2000&Body=Hi";
    let twilio = "providers/1/twilio/2010-04-01/Accounts/ACtest/Messages.json";
    let ses = r#"{"Destination":{"ToAddresses":["reader@example.test"]},"Content":{"Simple":{"Subject":{"Data":"Hi"},"Body":{"Text":{"Data":"Hi"}}}}}"#;
    for (id, (path, body)) in ids.iter().zip([
        ("http/1/emails", "{}"),
        ("http/1/emails", "{}"),
        (twilio, form),
        (twilio, form),
        ("providers/1/ses/v2/email/outbound-emails", ses),
        ("attempts", r#"{"generation":1}"#),
    ]) {
        let (status, body) = server
            .request("POST", &format!("{run}/{path}"), Some(KEY), body)
            .await
            .unwrap();
        assert_eq!((status, body), (200, json!({ "id": id }).to_string()));
    }
    // Resend keeps its keys for each endpoint, so this is its first email.
    assert_eq!(
        server.send(&run, Some(KEY), &email()).await,
        answer("answer-7")
    );
    let receipts = server.list(&run, "receipts").await;
    assert_eq!(
        column(&receipts, "idempotency_key_first_used_by"),
        json!([1, 1, 1, 1, 1, 1, 1])
    );
    assert_eq!(
        column(&receipts, "replays_attempt"),
        json!([null, null, null, null, null, null, null])
    );
}
