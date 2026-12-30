//! Send operations for applications using the Resend or Twilio SDK.
//!
//! Each route accepts the provider's documented send payload. Fields SleepAPI
//! does not capture, such as attachments, tags or status callbacks, are ignored
//! so that a real integration's request is not rejected.
use axum::{
    Form, Json, Router,
    extract::{
        DefaultBodyLimit, FromRequest, Path, Request, State,
        rejection::{JsonRejection, PathRejection},
    },
    http::{HeaderMap, HeaderValue, StatusCode, Version, header},
    response::{IntoResponse, Response},
    routing::post,
};
use serde::Deserialize;
use serde_json::{Value, json, value::RawValue};

use crate::{
    AppState, Object, aws,
    error::ApiError,
    runs::{
        Connection, Email, IDEMPOTENCY_KEY, IdempotencyKey, Message, Recipients, Sms,
        execute_attempt, fingerprint, parse_generation,
    },
};

/// Provider payloads carry HTML bodies and small inline attachments.
const MAX_PROVIDER_BODY_BYTES: usize = 256 * 1024;
/// Resend's documented limit.
const MAX_IDEMPOTENCY_KEY_CHARS: usize = 256;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/runs/{id}/providers/{generation}/resend/emails",
            post(resend),
        )
        .route(
            "/runs/{id}/providers/{generation}/twilio/2010-04-01/Accounts/{account}/Messages.json",
            post(twilio),
        )
        .merge(aws::routes())
        .layer(DefaultBodyLimit::max(MAX_PROVIDER_BODY_BYTES))
}

/// The Resend `POST /emails` body. Unlisted fields (headers, attachments, tags,
/// scheduled_at, and so on) are accepted and ignored, but a retry with the same
/// idempotency key has to repeat them.
#[derive(Deserialize)]
struct ResendEmail {
    from: String,
    to: Recipients,
    subject: String,
    text: Option<String>,
    html: Option<String>,
    cc: Option<Recipients>,
    bcc: Option<Recipients>,
    reply_to: Option<Recipients>,
}

/// An error in Resend's shape, which its SDKs decode.
pub(crate) fn resend_error(status: StatusCode, name: &str, message: &str) -> Value {
    json!({ "statusCode": status.as_u16(), "name": name, "message": message })
}

async fn resend(
    State(state): State<AppState>,
    path: Result<Path<(String, String)>, PathRejection>,
    version: Version,
    connection: Connection,
    headers: HeaderMap,
    payload: Result<Json<Box<RawValue>>, JsonRejection>,
) -> Result<Response, ApiError> {
    let Path((id, generation)) = path.map_err(invalid_path)?;
    let generation = parse_generation(&generation)?;
    if headers
        .get(IDEMPOTENCY_KEY)
        .is_some_and(|key| key.is_empty() || key.len() > MAX_IDEMPOTENCY_KEY_CHARS)
    {
        let status = StatusCode::BAD_REQUEST;
        let error = resend_error(
            status,
            "invalid_idempotency_key",
            "The idempotency key must contain 1 to 256 characters.",
        );
        return Ok((status, Json(error)).into_response());
    }
    let Json(body) = payload?;
    let body = body.get().as_bytes();
    let Json(Object(email)) = Json::<Object<ResendEmail>>::from_bytes(body)?;
    require_sender(&email.from)?;
    let message = Message::Email(Email {
        from: Some(email.from),
        to: email.to.compact(),
        subject: email.subject,
        text: email.text,
        html: email.html,
        cc: email.cc.map(Recipients::compact),
        bcc: email.bcc.map(Recipients::compact),
        reply_to: email.reply_to.map(Recipients::compact),
    });
    message.validate()?;
    let mut key = IdempotencyKey::read(&headers);
    if let Some(key) = &mut key {
        let Json(body) = Json::<Value>::from_bytes(body)?;
        key.body = Some(fingerprint(body));
    }
    execute_attempt(
        state,
        id,
        version,
        connection,
        generation,
        key,
        Some(message),
    )
    .await
}

/// The Twilio Messages create form, read as ordered pairs because `MediaUrl`
/// repeats. Other parameters (StatusCallback, ContentVariables, ...) are ignored.
#[derive(Default)]
struct TwilioSms {
    from: Option<String>,
    messaging_service_sid: Option<String>,
    to: Option<String>,
    body: Option<String>,
    media_urls: Vec<String>,
    content_sid: Option<String>,
}

impl TwilioSms {
    fn parse(pairs: Vec<(String, String)>) -> Result<Self, ApiError> {
        let mut sms = TwilioSms::default();
        for (name, value) in pairs {
            let slot = match name.as_str() {
                "From" => &mut sms.from,
                "MessagingServiceSid" => &mut sms.messaging_service_sid,
                "To" => &mut sms.to,
                "Body" => &mut sms.body,
                "ContentSid" => &mut sms.content_sid,
                "MediaUrl" => {
                    sms.media_urls.push(value);
                    continue;
                }
                _ => continue,
            };
            if slot.replace(value).is_some() {
                return Err(ApiError::new(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    format!("{name} must appear at most once"),
                ));
            }
        }
        Ok(sms)
    }
}

async fn twilio(
    State(state): State<AppState>,
    path: Result<Path<(String, String, String)>, PathRejection>,
    version: Version,
    connection: Connection,
    request: Request,
) -> Result<Response, ApiError> {
    let Path((id, generation, _account)) = path.map_err(invalid_path)?;
    let generation = parse_generation(&generation)?;
    let key = IdempotencyKey::read(request.headers());
    let sms = TwilioSms::parse(read_form(request, &state).await?)?;
    let sender = [&sms.from, &sms.messaging_service_sid]
        .into_iter()
        .flatten()
        .find(|sender| !sender.trim().is_empty());
    require_sender(sender.map_or("", String::as_str))?;
    let to = sms
        .to
        .filter(|to| !to.trim().is_empty())
        .ok_or_else(|| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "To is required"))?;
    if sms.body.is_none() && sms.media_urls.is_empty() && sms.content_sid.is_none() {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Body, MediaUrl or ContentSid is required",
        ));
    }
    let message = Message::Sms(Sms {
        from: sms.from,
        messaging_service_sid: sms.messaging_service_sid,
        to,
        text: sms.body,
        media_urls: sms.media_urls,
        content_sid: sms.content_sid,
    });
    execute_attempt(
        state,
        id,
        version,
        connection,
        generation,
        key,
        Some(message),
    )
    .await
}

/// The fields of a form in their order, because a name can repeat.
pub(crate) async fn read_form(
    mut request: Request,
    state: &AppState,
) -> Result<Vec<(String, String)>, ApiError> {
    let media = request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<mime::Mime>().ok());
    if media
        .is_none_or(|media| media.essence_str() != mime::APPLICATION_WWW_FORM_URLENCODED.as_ref())
    {
        return Err(ApiError::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "expected application/x-www-form-urlencoded",
        ));
    }
    // Axum Form checks the raw header with a case-sensitive prefix match.
    // Normalize the verified media type before delegating body limits and decoding.
    request.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/x-www-form-urlencoded"),
    );
    let Form(fields) = Form::<Vec<(String, String)>>::from_request(request, state)
        .await
        .map_err(|error| ApiError::new(error.status(), error.body_text()))?;
    Ok(fields)
}

pub(crate) fn invalid_path(error: PathRejection) -> ApiError {
    ApiError::new(error.status(), error.body_text())
}

fn require_sender(from: &str) -> Result<(), ApiError> {
    if from.trim().is_empty() {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "a sender is required",
        ));
    }
    Ok(())
}
