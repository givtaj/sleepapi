use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
};
use serde_json::{Value, json};
use sleepapi::{Config, router};
use tower::ServiceExt;

const JSON: &str = "application/json";
const FORM: &str = "application/x-www-form-urlencoded";

async fn request(
    app: &Router,
    method: &str,
    path: &str,
    media: &str,
    body: &str,
) -> (StatusCode, Value) {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .header(header::CONTENT_TYPE, media)
                .body(Body::from(body.to_owned()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 32 * 1024).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

#[tokio::test]
async fn rejected_provider_messages_do_not_consume_a_step() {
    let app = router(Config::default()).unwrap();
    let sequence = json!({"sequence":[{"status_code":200,"duration_ms":0},{"status_code":201,"duration_ms":0}]});
    let (status, run) = request(&app, "POST", "/runs", JSON, &sequence.to_string()).await;
    assert_eq!(status, StatusCode::CREATED);
    let base = format!("/runs/{}", run["run_id"].as_str().unwrap());
    let email_path = format!("{base}/providers/1/resend/emails");
    let sms_path = format!("{base}/providers/1/twilio/2010-04-01/Accounts/ACtest/Messages.json");
    let email = json!({"from":"test@example.test","to":["reader@example.test"],"subject":"test","text":"mail"});
    let sms = "From=%2B1000&To=%2B2000&Body=Hi+%2B+you";
    for (path, media, body, expected) in [
        (&email_path, JSON, "{", StatusCode::BAD_REQUEST),
        (&email_path, FORM, sms, StatusCode::UNSUPPORTED_MEDIA_TYPE),
        (&sms_path, JSON, "{}", StatusCode::UNSUPPORTED_MEDIA_TYPE),
        (
            &sms_path,
            "application/x-www-form-urlencoded-bogus",
            sms,
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
        ),
        (
            &sms_path,
            FORM,
            "From=a&To=b",
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            &sms_path,
            FORM,
            "From=a&To=b&To=c&Body=hi",
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            &sms_path,
            FORM,
            "From=a&To=b&Body=hi&MediaUrl=x",
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            &sms_path,
            FORM,
            "From=a&To=&Body=hi",
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        let (status, error) = request(&app, "POST", path, media, body).await;
        assert_eq!(status, expected, "{error}");
        assert_eq!(error["simulated"], false);
    }
    for invalid in [
        json!({"to":[]}),
        json!({"to":["a","b"]}),
        json!({"from":" "}),
        json!({"to":""}),
        json!({"html":"<p>hi</p>"}),
    ] {
        let mut payload = email.clone();
        payload
            .as_object_mut()
            .unwrap()
            .extend(invalid.as_object().unwrap().clone());
        let (status, _) = request(&app, "POST", &email_path, JSON, &payload.to_string()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let emailed = email.to_string();
    for (path, media, payload) in [
        (&email_path, JSON, emailed.as_str()),
        (&sms_path, FORM, sms),
    ] {
        let invalid_generation = path.replace("/providers/1/", "/providers/bad/");
        let (status, error) = request(&app, "POST", &invalid_generation, media, payload).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(error["simulated"], false);
        let stale = path.replace("/providers/1/", "/providers/2/");
        let (status, error) = request(&app, "POST", &stale, media, payload).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(error["simulated"], false);
    }
    let (_, empty) = request(&app, "GET", &format!("{base}/messages"), JSON, "").await;
    assert_eq!(empty["messages"], json!([]));
    assert_eq!(
        request(&app, "POST", &email_path, JSON, &emailed).await.0,
        StatusCode::OK
    );
    assert_eq!(
        request(
            &app,
            "POST",
            &sms_path,
            "Application/X-WWW-Form-Urlencoded; charset=UTF-8",
            sms
        )
        .await
        .0,
        StatusCode::CREATED
    );
    let (_, captured) = request(&app, "GET", &format!("{base}/messages"), JSON, "").await;
    assert_eq!(
        captured["messages"],
        json!([
            {"attempt":1,"status":200,"channel":"email","message":{"to":"reader@example.test","subject":"test","text":"mail"}},
            {"attempt":2,"status":201,"channel":"sms","message":{"to":"+2000","text":"Hi + you"}}
        ])
    );
}
