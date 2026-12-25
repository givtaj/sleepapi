//! The requests that the AWS SDKs send for one email or SMS, and SleepAPI's
//! answers. `examples/provider-sdks/aws.mjs` does the same with the real SDK.
use axum::{
    Router,
    body::{Body, to_bytes},
    extract::ConnectInfo,
    http::{HeaderMap, Request, header},
};
use serde_json::{Value, json};
use sleepapi::{Config, router, transport::FaultConnection};
use tower::ServiceExt;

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
            app: router(Config::default()).unwrap(),
            id: String::new(),
        };
        let body = json!({ "sequence": sequence }).to_string();
        let (status, _, body) = run
            .request("POST", "/runs", "application/json", &body)
            .await
            .unwrap();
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
        self.request("POST", &path, "application/json", &email.to_string())
            .await
    }

    async fn send_sms(&self, form: &str) -> Option<Answer> {
        let path = format!("/runs/{}/providers/latest/sns/", self.id);
        self.request("POST", &path, "application/x-www-form-urlencoded", form)
            .await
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
