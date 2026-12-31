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
            "From=a&From=c&To=b&Body=hi",
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            &sms_path,
            FORM,
            "To=b&Body=hi",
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
        json!({"to":vec!["a@example.test"; 51]}),
        json!({"from":" "}),
        json!({"to":""}),
        json!({"text":null}),
        json!({"cc":[""]}),
        json!({"subject":null}),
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
        assert_eq!(error["error"]["reason"], "stale_generation");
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
    // Both steps are used, so an extra send is refused and not listed.
    for (path, media, payload) in [
        (&email_path, JSON, emailed.as_str()),
        (&sms_path, FORM, sms),
    ] {
        let (status, error) = request(&app, "POST", path, media, payload).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(error["error"]["reason"], "sequence_exhausted");
    }
    let (_, captured) = request(&app, "GET", &format!("{base}/messages"), JSON, "").await;
    assert_eq!(
        captured["messages"],
        json!([
            {"attempt":1,"status":200,"channel":"email","message":{"from":"test@example.test","to":"reader@example.test","subject":"test","text":"mail"}},
            {"attempt":2,"status":201,"channel":"sms","message":{"from":"+1000","to":"+2000","text":"Hi + you"}}
        ])
    );
}

async fn create_run(app: &Router, statuses: &[u16]) -> String {
    let steps: Vec<_> = statuses
        .iter()
        .map(|status| json!({"status_code":status,"duration_ms":0}))
        .collect();
    let (status, run) = request(
        app,
        "POST",
        "/runs",
        JSON,
        &json!({ "sequence": steps }).to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    format!("/runs/{}", run["run_id"].as_str().unwrap())
}

#[tokio::test]
async fn latest_provider_generation_follows_resets() {
    let app = router(Config::default()).unwrap();
    let base = create_run(&app, &[201, 202]).await;
    let email_path = format!("{base}/providers/latest/resend/emails");
    let sms_path =
        format!("{base}/providers/latest/twilio/2010-04-01/Accounts/ACtest/Messages.json");
    let email = json!({"from":"sender@example.test","to":"reader@example.test","subject":"Hi","text":"mail"}).to_string();
    let sms = "From=%2B1000&To=%2B2000&Body=Hi";
    assert_eq!(
        request(&app, "POST", &email_path, JSON, &email).await.0,
        StatusCode::CREATED
    );
    let reset = json!({"generation":1}).to_string();
    let (status, summary) = request(&app, "POST", &format!("{base}/reset"), JSON, &reset).await;
    assert_eq!(
        (status, summary["generation"].clone()),
        (StatusCode::OK, json!(2))
    );
    // The same URLs reach generation 2 and its first step, from either provider.
    assert_eq!(
        request(&app, "POST", &sms_path, FORM, sms).await.0,
        StatusCode::CREATED
    );
    assert_eq!(
        request(&app, "POST", &email_path, JSON, &email).await.0,
        StatusCode::ACCEPTED
    );
    let (_, captured) = request(&app, "GET", &format!("{base}/messages"), JSON, "").await;
    assert_eq!(captured["generation"], 2);
    assert_eq!(captured["messages"][0]["channel"], "sms");
    assert_eq!(captured["messages"][1]["channel"], "email");
}

#[tokio::test]
async fn resend_accepts_the_full_send_payload() {
    let app = router(Config::default()).unwrap();
    let base = create_run(&app, &[200, 200]).await;
    let path = format!("{base}/providers/1/resend/emails");
    // An HTML-only message with every documented Resend send field.
    let html = format!("<p>{}</p>", "x".repeat(20 * 1024));
    let full = json!({
        "from": "Acme <sender@example.test>",
        "to": ["one@example.test", "two@example.test"],
        "subject": "Receipt",
        "html": html,
        "cc": "cc@example.test",
        "bcc": ["bcc@example.test"],
        "reply_to": ["reply@example.test"],
        "headers": {"X-Entity-Ref-ID": "123"},
        "attachments": [{"filename": "receipt.txt", "content": "aGVsbG8="}],
        "tags": [{"name": "category", "value": "receipt"}],
        "scheduled_at": "in 1 min",
    });
    let (status, body) = request(&app, "POST", &path, JSON, &full.to_string()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let both = json!({
        "from": "sender@example.test", "to": "reader@example.test",
        "subject": "Hi", "text": "plain", "html": "<p>rich</p>",
    });
    assert_eq!(
        request(&app, "POST", &path, JSON, &both.to_string())
            .await
            .0,
        StatusCode::OK
    );
    let (_, captured) = request(&app, "GET", &format!("{base}/messages"), JSON, "").await;
    assert_eq!(
        captured["messages"],
        json!([
            {"attempt":1,"status":200,"channel":"email","message":{
                "from":"Acme <sender@example.test>","to":["one@example.test","two@example.test"],"subject":"Receipt","html":html,
                "cc":"cc@example.test","bcc":"bcc@example.test","reply_to":"reply@example.test"}},
            {"attempt":2,"status":200,"channel":"email","message":{
                "from":"sender@example.test","to":"reader@example.test","subject":"Hi","text":"plain","html":"<p>rich</p>"}}
        ])
    );
}

#[tokio::test]
async fn twilio_accepts_the_full_create_form() {
    let app = router(Config::default()).unwrap();
    let base = create_run(&app, &[201, 201, 201]).await;
    let path = format!("{base}/providers/1/twilio/2010-04-01/Accounts/ACtest/Messages.json");
    let mms = "MessagingServiceSid=MG1&To=%2B2000&MediaUrl=https%3A%2F%2Fexample.test%2Fa.png\
        &MediaUrl=https%3A%2F%2Fexample.test%2Fb.png&StatusCallback=https%3A%2F%2Fexample.test%2Fcb\
        &ValidityPeriod=600&ShortenUrls=true";
    let template = "From=%2B1000&To=%2B2000&ContentSid=HX1&ContentVariables=%7B%7D";
    let text = "From=%2B1000&To=%2B2000&Body=hello&SendAsMms=false";
    for form in [mms, template, text] {
        let (status, body) = request(&app, "POST", &path, FORM, form).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    let (_, captured) = request(&app, "GET", &format!("{base}/messages"), JSON, "").await;
    assert_eq!(
        captured["messages"],
        json!([
            {"attempt":1,"status":201,"channel":"sms","message":{
                "messaging_service_sid":"MG1","to":"+2000",
                "media_urls":["https://example.test/a.png","https://example.test/b.png"]}},
            {"attempt":2,"status":201,"channel":"sms","message":{"from":"+1000","to":"+2000","content_sid":"HX1"}},
            {"attempt":3,"status":201,"channel":"sms","message":{"from":"+1000","to":"+2000","text":"hello"}}
        ])
    );
}

#[tokio::test]
async fn provider_body_limit_is_bounded() {
    let app = router(Config::default()).unwrap();
    let base = create_run(&app, &[200]).await;
    let path = format!("{base}/providers/1/resend/emails");
    let huge = json!({
        "from":"a@example.test","to":"b@example.test","subject":"s",
        "html":"x".repeat(300 * 1024),
    });
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(&path)
                .header(header::CONTENT_TYPE, JSON)
                .body(Body::from(huge.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    let (_, run) = request(&app, "GET", &base, JSON, "").await;
    assert_eq!(run["generation_attempts"], 0);
}

#[tokio::test]
async fn native_email_route_accepts_html_and_recipient_lists() {
    let app = router(Config::default()).unwrap();
    let base = create_run(&app, &[202, 202]).await;
    let path = format!("{base}/email");
    let html = json!({"generation":1,"message":{"to":["a@example.test","b@example.test"],"subject":"s","html":"<p>h</p>"}});
    assert_eq!(
        request(&app, "POST", &path, JSON, &html.to_string())
            .await
            .0,
        StatusCode::ACCEPTED
    );
    let empty = json!({"generation":1,"message":{"to":"a@example.test","subject":"s"}});
    assert_eq!(
        request(&app, "POST", &path, JSON, &empty.to_string())
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let (_, run) = request(&app, "GET", &base, JSON, "").await;
    assert_eq!(run["generation_attempts"], 1);
}

#[tokio::test]
async fn native_email_route_captures_a_list_of_one_address_as_a_string() {
    let app = router(Config::default()).unwrap();
    let base = create_run(&app, &[202]).await;
    let email = json!({"generation":1,"message":{
        "to":["a@example.test"],"cc":["b@example.test"],"bcc":["c@example.test","d@example.test"],
        "reply_to":["e@example.test"],"subject":"s","text":"t"}});
    let path = format!("{base}/email");
    let (status, _) = request(&app, "POST", &path, JSON, &email.to_string()).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let (_, captured) = request(&app, "GET", &format!("{base}/messages"), JSON, "").await;
    assert_eq!(
        captured["messages"][0]["message"],
        json!({
            "to":"a@example.test","cc":"b@example.test","bcc":["c@example.test","d@example.test"],
            "reply_to":"e@example.test","subject":"s","text":"t"})
    );
}

#[tokio::test]
async fn native_sms_route_refuses_an_empty_number() {
    let app = router(Config::default()).unwrap();
    let base = create_run(&app, &[202]).await;
    let path = format!("{base}/sms");
    let sms = |to| json!({"generation":1,"message":{"to":to,"text":"hi"}}).to_string();
    for to in ["", " "] {
        let (status, error) = request(&app, "POST", &path, JSON, &sms(to)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{error}");
        assert_eq!(error["error"]["message"], "to must not be empty");
    }
    // The refused sends used no step, so this one gets the scripted answer.
    let (status, _) = request(&app, "POST", &path, JSON, &sms("+2000")).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let (_, captured) = request(&app, "GET", &format!("{base}/messages"), JSON, "").await;
    assert_eq!(
        captured["messages"],
        json!([{"attempt":1,"status":202,"channel":"sms","message":{"to":"+2000","text":"hi"}}])
    );
}
