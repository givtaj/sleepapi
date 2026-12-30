//! The requests that the AWS SDKs send for one email or SMS, and SleepAPI's
//! answers. `examples/provider-sdks/aws.mjs` does the same with the real SDK.
use std::{
    io::{self, Write},
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Router,
    body::{Body, to_bytes},
    extract::ConnectInfo,
    http::{HeaderMap, Request, header},
};
use serde_json::{Value, json};
use sleepapi::{Config, router, transport::FaultConnection};
use tokio::time::timeout;
use tower::ServiceExt;

const JSON: &str = "application/json";
const FORM: &str = "application/x-www-form-urlencoded";
const SMS: &str = "Action=Publish&Version=2010-03-31&PhoneNumber=%2B12025550123\
    &Message=Order%20%2312%20%26%20tax";

type Answer = (u16, HeaderMap, String);

struct Run {
    app: Router,
    id: String,
}

impl Run {
    async fn start(sequence: Value) -> Self {
        let mut run = Run {
            app: router(Config {
                max_in_flight: 1,
                ..Config::default()
            })
            .unwrap(),
            id: String::new(),
        };
        let body = json!({ "sequence": sequence }).to_string();
        let (status, _, body) = run.request("POST", "/runs", JSON, &body).await.unwrap();
        assert_eq!(status, 201, "{body}");
        let created: Value = serde_json::from_str(&body).unwrap();
        run.id = created["run_id"].as_str().unwrap().into();
        run
    }

    /// `None` when the reply is lost.
    async fn request(&self, method: &str, path: &str, media: &str, body: &str) -> Option<Answer> {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::CONTENT_TYPE, media)
            .header("amz-sdk-request", "attempt=1; max=3")
            .header("x-amz-date", "20261225T120000Z")
            .header(
                header::AUTHORIZATION,
                "AWS4-HMAC-SHA256 Credential=made-up-key/20261225/us-east-1/ses/aws4_request, \
                 SignedHeaders=amz-sdk-request;host;x-amz-date, Signature=made-up-signature",
            )
            .body(Body::from(body.to_owned()))
            .unwrap();
        request
            .extensions_mut()
            .insert(ConnectInfo(FaultConnection::default()));
        let (head, body) = self
            .app
            .clone()
            .oneshot(request)
            .await
            .unwrap()
            .into_parts();
        let body = to_bytes(body, 64 * 1024).await.ok()?;
        let body = String::from_utf8(body.to_vec()).unwrap();
        Some((head.status.as_u16(), head.headers, body))
    }

    async fn send_email(&self, email: &Value) -> Option<Answer> {
        let path = format!(
            "/runs/{}/providers/latest/ses/v2/email/outbound-emails",
            self.id
        );
        self.request("POST", &path, JSON, &email.to_string()).await
    }

    async fn send_sms(&self, form: &str) -> Option<Answer> {
        let path = format!("/runs/{}/providers/latest/sns/", self.id);
        self.request("POST", &path, FORM, form).await
    }

    /// The `messages` or the `receipts` of the run.
    async fn list(&self, name: &str) -> Value {
        let path = format!("/runs/{}/{name}", self.id);
        let (status, _, body) = self.request("GET", &path, "", "").await.unwrap();
        assert_eq!(status, 200, "{body}");
        serde_json::from_str::<Value>(&body).unwrap()[name].take()
    }
}

fn email() -> Value {
    json!({
        "FromEmailAddress": "sender@example.com",
        "Destination": {"ToAddresses": ["reader@example.com"]},
        "Content": {"Simple": {
            "Subject": {"Data": "Receipt"},
            "Body": {"Text": {"Data": "Order #12"}, "Html": {"Data": "<p>Order #12</p>"}},
        }},
    })
}

fn accept() -> Value {
    json!({"status_code":200,"duration_ms":0})
}

fn fail(status: u16) -> Value {
    json!({"status_code":status,"duration_ms":0})
}

/// A success whose reply is lost.
fn lose() -> Value {
    json!({"status_code":200,"duration_ms":0,"fault":{"type":"accept_then_drop"}})
}

#[tokio::test]
async fn an_email_repeated_after_a_lost_reply_is_a_second_email() {
    let run = Run::start(json!([lose(), accept()])).await;
    assert!(run.send_email(&email()).await.is_none());
    let (status, headers, body) = run.send_email(&email()).await.unwrap();
    assert_eq!(status, 200, "{body}");
    assert_eq!(headers[header::CONTENT_TYPE], "application/json");
    let answer: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(answer, json!({"MessageId": format!("{}-1-2", run.id)}));
    let message = json!({
        "from": "sender@example.com", "to": "reader@example.com", "subject": "Receipt",
        "text": "Order #12", "html": "<p>Order #12</p>",
    });
    assert_eq!(
        run.list("messages").await,
        json!([
            {"attempt":1,"status":200,"channel":"email","message":message},
            {"attempt":2,"status":200,"channel":"email","message":message},
        ])
    );
}

#[tokio::test]
async fn an_sms_repeated_after_a_lost_reply_is_a_second_sms() {
    let run = Run::start(json!([lose(), accept()])).await;
    assert!(run.send_sms(SMS).await.is_none());
    let (status, headers, body) = run.send_sms(SMS).await.unwrap();
    assert_eq!(status, 200, "{body}");
    assert_eq!(headers[header::CONTENT_TYPE], "text/xml");
    assert_eq!(
        body,
        format!(
            "<PublishResponse xmlns=\"http://sns.amazonaws.com/doc/2010-03-31/\">\
             <PublishResult><MessageId>{}-1-2</MessageId></PublishResult></PublishResponse>",
            run.id
        )
    );
    let message = json!({"to":"+12025550123","text":"Order #12 & tax"});
    assert_eq!(
        run.list("messages").await,
        json!([
            {"attempt":1,"status":200,"channel":"sms","message":message},
            {"attempt":2,"status":200,"channel":"sms","message":message},
        ])
    );
}

#[tokio::test]
async fn an_email_that_is_not_repeated_was_still_sent_once() {
    let run = Run::start(json!([lose(), accept()])).await;
    assert!(run.send_email(&email()).await.is_none());
    assert_eq!(run.list("messages").await.as_array().unwrap().len(), 1);
    assert_eq!(run.list("receipts").await[0]["provider_accepted"], true);
}

#[track_caller]
fn assert_error((status, headers, body): &Answer, expected: u16, name: &str, message: &str) {
    assert_eq!(*status, expected, "{body}");
    if headers[header::CONTENT_TYPE] == JSON {
        let error: Value = serde_json::from_str(body).unwrap();
        assert_eq!(error, json!({"__type": name, "message": message}));
        return;
    }
    assert_eq!(headers[header::CONTENT_TYPE], "text/xml");
    let fault = if expected < 500 { "Sender" } else { "Receiver" };
    assert_eq!(
        *body,
        format!(
            "<ErrorResponse xmlns=\"http://sns.amazonaws.com/doc/2010-03-31/\"><Error>\
             <Type>{fault}</Type><Code>{name}</Code><Message>{message}</Message></Error></ErrorResponse>"
        )
    );
}

#[tokio::test]
async fn a_failure_in_the_script_gets_awss_name_for_it() {
    for (status, email_error, sms_error) in [
        (400, "BadRequestException", "InvalidParameter"),
        (401, "NotAuthorized", "NotAuthorized"),
        (403, "AccessDeniedException", "AuthorizationError"),
        (404, "NotFoundException", "NotFound"),
        (408, "RequestTimeoutException", "InvalidParameter"),
        (413, "RequestEntityTooLargeException", "InvalidParameter"),
        (429, "TooManyRequestsException", "Throttled"),
        (500, "InternalFailure", "InternalError"),
        (503, "ServiceUnavailable", "ServiceUnavailable"),
        (504, "InternalFailure", "InternalError"),
    ] {
        let run = Run::start(json!([fail(status), fail(status)])).await;
        for (answer, name) in [
            (run.send_email(&email()).await.unwrap(), email_error),
            (run.send_sms(SMS).await.unwrap(), sms_error),
        ] {
            let (code, headers, body) = &answer;
            assert_eq!(*code, status);
            assert!(body.contains(name), "{status}: {body}");
            assert!(body.contains("Simulated "), "{status}: {body}");
            let wait = matches!(status, 429 | 503).then_some("1");
            assert_eq!(
                headers
                    .get("retry-after")
                    .map(|value| value.to_str().unwrap()),
                wait
            );
        }
    }
    let run = Run::start(json!([fail(429), fail(503)])).await;
    assert_error(
        &run.send_email(&email()).await.unwrap(),
        429,
        "TooManyRequestsException",
        "Simulated provider rate limit exceeded. Retry later.",
    );
    assert_error(
        &run.send_sms(SMS).await.unwrap(),
        503,
        "ServiceUnavailable",
        "Simulated provider is temporarily unavailable. Retry later.",
    );
    let messages = run.list("messages").await;
    assert_eq!(messages[0]["status"], 429);
    assert_eq!(messages[1]["status"], 503);
}

#[tokio::test]
async fn an_answer_in_the_script_stays_as_it_is() {
    let rejected = r#"{"__type":"MessageRejected","message":"Email address is not verified."}"#;
    let run = Run::start(json!([
        {"status_code":400,"duration_ms":0,"fixture":{"body":rejected}},
        {"status_code":429,"duration_ms":0,
         "fixture":{"body":"<x/>","content_type":"application/xml","headers":{"retry-after":"7"}}},
    ]))
    .await;
    let (status, _, body) = run.send_email(&email()).await.unwrap();
    assert_eq!((status, body.as_str()), (400, rejected));
    let (status, headers, body) = run.send_sms(SMS).await.unwrap();
    assert_eq!((status, body.as_str()), (429, "<x/>"));
    assert_eq!(headers[header::CONTENT_TYPE], "application/xml");
    assert_eq!(headers["retry-after"], "7");
}

#[tokio::test]
async fn unsupported_content_is_refused_and_uses_no_step() {
    let run = Run::start(json!([accept()])).await;
    let with = |field: &str, value: Value| {
        let mut email = email();
        email[field] = value;
        email
    };
    let only_simple = "SleepAPI accepts only Content.Simple, no raw or template content";
    let no_address = "SleepAPI needs an address in Destination.ToAddresses";
    let subject = json!({"Data":"Receipt"});
    for (email, message) in [
        (
            with("Content", json!({"Raw":{"Data":"RnJvbTo="}})),
            only_simple,
        ),
        (
            with("Content", json!({"Template":{"TemplateName":"receipt"}})),
            only_simple,
        ),
        (
            with(
                "Destination",
                json!({"BccAddresses":["reader@example.com"]}),
            ),
            no_address,
        ),
        (with("Destination", json!({"ToAddresses":[]})), no_address),
        (
            with("Destination", json!({"ToAddresses":[""]})),
            "to must contain 1..=50 non-empty addresses",
        ),
        (
            with("Content", json!({"Simple":{"Subject":subject,"Body":{}}})),
            "an email requires text or html",
        ),
    ] {
        let answer = run.send_email(&email).await.unwrap();
        assert_error(&answer, 400, "invalid_request", message);
    }
    let (status, _, body) = run.send_email(&json!({})).await.unwrap();
    assert_eq!(status, 400);
    assert!(body.contains("missing field `Content`"), "{body}");

    let only_phone =
        "SleepAPI accepts Publish only to a PhoneNumber, not to a TopicArn or TargetArn";
    let only_publish = "SleepAPI accepts only the SNS action Publish";
    for (form, message) in [
        (
            "Action=Publish&TopicArn=arn%3Aaws%3Asns&Message=Hi",
            only_phone,
        ),
        (
            "Action=Publish&TargetArn=arn%3Aaws%3Asns&Message=Hi",
            only_phone,
        ),
        ("Action=PublishBatch&TopicArn=arn%3Aaws%3Asns", only_publish),
        ("PhoneNumber=%2B12025550123&Message=Hi", only_publish),
        ("Action=Publish&Message=Hi", "PhoneNumber is required"),
        (
            "Action=Publish&PhoneNumber=&Message=Hi",
            "PhoneNumber is required",
        ),
        (
            "Action=Publish&PhoneNumber=%2B12025550123",
            "Message is required",
        ),
    ] {
        let answer = run.send_sms(form).await.unwrap();
        assert_error(&answer, 400, "invalid_request", message);
    }
    assert_eq!(run.list("receipts").await, json!([]));
    assert_eq!(run.send_sms(SMS).await.unwrap().0, 200);
}

#[tokio::test]
async fn sleepapis_own_refusals_have_awss_shape_and_their_own_name() {
    let slow = json!({"status_code":200,"duration_ms":200});
    let run = Run::start(json!([slow, slow])).await;
    let email = email();
    let busy = "All simulation slots are busy; retry later.";
    let (first, second) = tokio::join!(run.send_email(&email), run.send_email(&email));
    assert_eq!(first.unwrap().0, 200);
    assert_error(&second.unwrap(), 429, "capacity_exceeded", busy);
    let (first, second) = tokio::join!(run.send_sms(SMS), run.send_sms(SMS));
    assert_eq!(first.unwrap().0, 200);
    let refused = second.unwrap();
    assert_error(&refused, 429, "capacity_exceeded", busy);
    assert_eq!(refused.1["retry-after"], "1");

    let exhausted = "sequence exhausted; reset the run before retrying";
    let answer = run.send_email(&email).await.unwrap();
    assert_error(&answer, 409, "sequence_exhausted", exhausted);
    let answer = run.send_sms(SMS).await.unwrap();
    assert_error(&answer, 409, "sequence_exhausted", exhausted);

    let id = &run.id;
    for (path, status, name, message) in [
        (
            "/runs/gone/providers/latest/sns".to_owned(),
            404,
            "not_found",
            "run not found or expired",
        ),
        (
            format!("/runs/{id}/providers/2/sns"),
            409,
            "stale_generation",
            "stale generation; inspect the run before retrying",
        ),
        (
            format!("/runs/{id}/providers/first/sns"),
            400,
            "invalid_request",
            "generation must be a positive integer or latest",
        ),
    ] {
        let answer = run.request("POST", &path, FORM, SMS).await.unwrap();
        assert_error(&answer, status, name, message);
    }
    let path = format!("/runs/{id}/providers/1/sns");
    let answer = run.request("POST", &path, JSON, "{}").await.unwrap();
    assert_error(
        &answer,
        415,
        "unsupported_media_type",
        "expected application/x-www-form-urlencoded",
    );
    let large = format!("{SMS}{}", "x".repeat(300 * 1024));
    let (status, _, body) = run.send_sms(&large).await.unwrap();
    assert_eq!(status, 413);
    assert!(body.contains("<Code>payload_too_large</Code>"), "{body}");
}

#[tokio::test]
async fn the_sns_address_works_without_a_slash_at_its_end() {
    let run = Run::start(json!([accept()])).await;
    let path = format!("/runs/{}/providers/1/sns", run.id);
    // Python's SDK names the character set as well.
    let media = "application/x-www-form-urlencoded; charset=utf-8";
    let (status, _, body) = run.request("POST", &path, media, SMS).await.unwrap();
    assert_eq!(status, 200);
    assert!(body.contains(&format!("<MessageId>{}-1-1</MessageId>", run.id)));
}

#[tokio::test]
async fn a_late_reply_that_the_program_gave_up_on_was_still_an_email() {
    let run = Run::start(json!([{"status_code":200,"duration_ms":20_000}, accept()])).await;
    let email = email();
    let wait = timeout(Duration::from_millis(50), run.send_email(&email));
    assert!(wait.await.is_err());
    assert_eq!(run.send_email(&email).await.unwrap().0, 200);
    assert_eq!(run.list("messages").await.as_array().unwrap().len(), 2);
    let receipts = run.list("receipts").await;
    assert_eq!(receipts[0]["outcome"], "handler_cancelled");
}

#[tokio::test]
async fn all_addresses_are_captured_and_other_fields_are_ignored() {
    let run = Run::start(json!([accept(), accept()])).await;
    let email = json!({
        "FromEmailAddress": "Shop <sender@example.com>",
        "Destination": {
            "ToAddresses": ["one@example.com", "two@example.com"],
            "CcAddresses": ["cc@example.com"],
            "BccAddresses": ["bcc@example.com"],
        },
        "ReplyToAddresses": ["reply@example.com"],
        "Content": {"Simple": {
            "Subject": {"Data": "Receipt", "Charset": "UTF-8"},
            "Body": {"Html": {"Data": "<p>Order #12</p>", "Charset": "UTF-8"}},
            "Attachments": [{"FileName": "receipt.txt", "RawContent": "T3JkZXI="}],
        }},
        "EmailTags": [{"Name": "kind", "Value": "receipt"}],
        "ConfigurationSetName": "receipts",
    });
    assert_eq!(run.send_email(&email).await.unwrap().0, 200);
    let sms = format!(
        "{SMS}&MessageAttributes.entry.1.Name=AWS.SNS.SMS.SenderID\
         &MessageAttributes.entry.1.Value.DataType=String\
         &MessageAttributes.entry.1.Value.StringValue=Shop"
    );
    assert_eq!(run.send_sms(&sms).await.unwrap().0, 200);
    let messages = run.list("messages").await;
    assert_eq!(
        messages[0]["message"],
        json!({
            "from": "Shop <sender@example.com>", "to": ["one@example.com", "two@example.com"],
            "cc": "cc@example.com", "bcc": "bcc@example.com", "reply_to": "reply@example.com",
            "subject": "Receipt", "html": "<p>Order #12</p>",
        })
    );
    assert_eq!(
        messages[1]["message"],
        json!({"to":"+12025550123","text":"Order #12 & tax"})
    );
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn the_key_and_its_signature_are_kept_nowhere() {
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    tracing::info!("the log works");
    let run = Run::start(json!([accept(), fail(503)])).await;
    let mut shown = String::new();
    for answer in [
        run.send_email(&email()).await,
        run.send_sms(SMS).await,
        run.send_email(&json!({})).await,
        run.send_sms("Action=Publish").await,
        run.send_sms(SMS).await,
    ] {
        shown += &answer.unwrap().2;
    }
    let messages = run.list("messages").await;
    // Two that took a step, and the last one, which found none left.
    assert_eq!(messages.as_array().unwrap().len(), 3);
    shown += &messages.to_string();
    shown += &run.list("receipts").await.to_string();
    shown += std::str::from_utf8(&log.0.lock().unwrap()).unwrap();
    assert!(shown.contains("the log works"));
    assert!(!shown.contains("made-up"), "{shown}");
}
