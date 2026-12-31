use serde_json::json;
use sleepapi::{Email, Error, Reply, Request, Sim, Sms};
use std::time::Duration;

/// The kind of code under test: retries once on 429 after Retry-After.
async fn send_welcome(sim: &Sim, email: Email) -> Result<String, String> {
    let mut reply = sim
        .email()
        .send(email.clone())
        .await
        .map_err(|e| e.to_string())?;
    if reply.status == 429 {
        tokio::time::sleep(reply.retry_after().unwrap_or_default()).await;
        reply = sim.email().send(email).await.map_err(|e| e.to_string())?;
    }
    if !reply.is_success() {
        return Err(format!("provider returned {}", reply.status));
    }
    let body: serde_json::Value = reply.json().map_err(|e| e.to_string())?;
    Ok(body["id"].as_str().unwrap_or_default().to_owned())
}

#[tokio::test(start_paused = true)]
async fn email_retries_after_rate_limit() {
    let sim = Sim::new();
    sim.email()
        .reply(Reply::status(429).retry_after(2))
        .reply(Reply::status(202).json(json!({"id": "msg_1"})));
    let email = Email::new("ada@example.test", "Welcome")
        .from("noreply@example.test")
        .text("Hello Ada");

    let start = tokio::time::Instant::now();
    assert_eq!(send_welcome(&sim, email.clone()).await.unwrap(), "msg_1");
    assert!(start.elapsed() >= Duration::from_secs(2));
    assert_eq!(sim.email().sent(), vec![email.clone(), email]);
    assert_eq!(sim.email().remaining(), 0);
}

#[tokio::test]
async fn server_error_is_returned() {
    let sim = Sim::new();
    sim.email().reply(Reply::status(500));
    let err = send_welcome(&sim, Email::new("ada@example.test", "Hi")).await;
    assert_eq!(err, Err("provider returned 500".into()));
}

#[tokio::test(start_paused = true)]
async fn delay_can_trip_a_timeout() {
    let sim = Sim::new();
    sim.sms().reply(Reply::ok().delay(Duration::from_secs(30)));
    let sms = Sms::new("+12025550123", "Your code is 1234");
    let result = tokio::time::timeout(Duration::from_secs(5), sim.sms().send(sms.clone())).await;
    assert!(result.is_err(), "send should still be waiting");
    assert_eq!(sim.sms().last(), Some(sms));
}

#[tokio::test]
async fn lost_reply_is_still_captured() {
    let sim = Sim::new();
    sim.sms().reply(Reply::lost());
    let sms = Sms::new("+12025550123", "Hello").from("+12025550100");
    assert_eq!(sim.sms().send(sms.clone()).await, Err(Error::ReplyLost));
    assert_eq!(sim.sms().sent(), vec![sms]);
}

#[tokio::test]
async fn unscripted_sends_get_ok_and_channels_are_independent() {
    let sim = Sim::new();
    let reply = sim
        .request()
        .send(Request::post("https://hooks.slack.test/T0/B0").json(&json!({"text": "deployed"})))
        .await
        .unwrap();
    assert_eq!(reply.status, 200);
    assert!(sim.email().sent().is_empty());
    let sent = sim.request().last().unwrap();
    assert_eq!(sent.body_json(), Some(json!({"text": "deployed"})));
    assert_eq!(sent.headers["content-type"], "application/json");
}

#[cfg(feature = "server")]
mod server {
    use super::*;
    use reqwest::header::HeaderValue;

    #[tokio::test]
    async fn http_requests_are_captured_and_scripted() {
        let sim = Sim::new();
        sim.request()
            .reply(Reply::status(429).retry_after(1).body("rate_limited"))
            .reply(Reply::ok().body("ok"));
        let server = sim.serve().await.unwrap();
        let client = reqwest::Client::new();
        let webhook = format!("{}/services/T0/B0?x=1", server.url());

        let first = client
            .post(&webhook)
            .json(&json!({"text": "hi"}))
            .send()
            .await
            .unwrap();
        assert_eq!(first.status(), 429);
        assert_eq!(first.headers()["retry-after"], "1");
        let second = client
            .post(&webhook)
            .json(&json!({"text": "hi"}))
            .send()
            .await
            .unwrap();
        assert_eq!(second.text().await.unwrap(), "ok");

        let sent = sim.request().sent();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].method, "POST");
        assert_eq!(sent[0].url, "/services/T0/B0?x=1");
        assert_eq!(sent[0].body_json(), Some(json!({"text": "hi"})));
    }

    #[tokio::test]
    async fn lost_reply_closes_the_connection() {
        let sim = Sim::new();
        sim.request().reply(Reply::lost());
        let server = sim.serve().await.unwrap();
        let result = reqwest::Client::new()
            .post(format!("{}/callback", server.url()))
            .body("payload")
            .send()
            .await;
        assert!(result.is_err());
        assert_eq!(sim.request().last().unwrap().body, "payload");
    }

    #[tokio::test]
    async fn a_dropped_server_answers_no_connected_client() {
        let sim = Sim::new();
        let server = sim.serve().await.unwrap();
        let url = server.url();
        // Reading the whole reply keeps this client connected for its next send.
        let connected = reqwest::Client::new();
        let first = connected.post(&url).send().await.unwrap();
        first.text().await.unwrap();
        sim.request().reply(Reply::ok().delay_ms(200));
        let waiting = tokio::spawn(reqwest::Client::new().post(&url).send());
        while sim.request().sent().len() < 2 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }

        drop(server);
        let waiting_fails = waiting.await.unwrap().is_err();
        let next_send_fails = connected.post(&url).send().await.is_err();
        assert_eq!(
            (waiting_fails, next_send_fails, sim.request().sent().len()),
            (true, true, 2)
        );
    }

    #[tokio::test]
    async fn repeated_and_non_ascii_headers_and_a_binary_body_are_captured() {
        let sim = Sim::new();
        let server = sim.serve().await.unwrap();
        let image = b"\x89PNG\r\n\xff\0";
        reqwest::Client::new()
            .post(server.url())
            .header("idempotency-key", "key-1")
            .header("idempotency-key", "key-2")
            .header("x-name", HeaderValue::from_bytes("Zoë".as_bytes()).unwrap())
            .body(image.to_vec())
            .send()
            .await
            .unwrap();

        let sent = sim.request().last().unwrap();
        let header = |name: &str| sent.headers.get(name).map(String::as_str);
        assert_eq!(
            (
                header("idempotency-key"),
                header("x-name"),
                sent.body_bytes()
            ),
            (Some("key-1, key-2"), Some("Zoë"), &image[..])
        );
    }
}
