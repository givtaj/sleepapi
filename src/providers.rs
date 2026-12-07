//! Text-only send operations for applications using the Resend or Twilio SDK.
use axum::{
    Form, Json, Router,
    extract::{
        FromRequest, Path, Request, State,
        rejection::{JsonRejection, PathRejection},
    },
    http::{HeaderValue, StatusCode, Version, header},
    response::Response,
    routing::post,
};
use serde::Deserialize;

use crate::{
    AppState, Object,
    error::ApiError,
    runs::{Connection, Email, Message, Sms, execute_attempt},
};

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
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Recipient {
    Single(String),
    List([String; 1]),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResendEmail {
    from: String,
    to: Recipient,
    subject: String,
    text: String,
}

async fn resend(
    State(state): State<AppState>,
    path: Result<Path<(String, u64)>, PathRejection>,
    version: Version,
    connection: Connection,
    payload: Result<Json<Object<ResendEmail>>, JsonRejection>,
) -> Result<Response, ApiError> {
    let Path((id, generation)) = path.map_err(invalid_path)?;
    let Json(Object(email)) = payload?;
    let to = match email.to {
        Recipient::Single(to) | Recipient::List([to]) => to,
    };
    require_addresses(&email.from, &to)?;
    let message = Message::Email(Email {
        to,
        subject: email.subject,
        text: email.text,
    });
    execute_attempt(state, id, version, connection, generation, Some(message)).await
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
struct TwilioSms {
    from: String,
    to: String,
    body: String,
}

async fn twilio(
    State(state): State<AppState>,
    path: Result<Path<(String, u64, String)>, PathRejection>,
    version: Version,
    connection: Connection,
    mut request: Request,
) -> Result<Response, ApiError> {
    let Path((id, generation, _account)) = path.map_err(invalid_path)?;
    let media = request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<mime::Mime>().ok());
    if !media
        .is_some_and(|media| media.essence_str() == mime::APPLICATION_WWW_FORM_URLENCODED.as_ref())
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
    let Form(sms) = Form::<TwilioSms>::from_request(request, &state)
        .await
        .map_err(|error| ApiError::new(error.status(), error.body_text()))?;
    require_addresses(&sms.from, &sms.to)?;
    let message = Message::Sms(Sms {
        to: sms.to,
        text: sms.body,
    });
    execute_attempt(state, id, version, connection, generation, Some(message)).await
}

fn invalid_path(error: PathRejection) -> ApiError {
    ApiError::new(error.status(), error.body_text())
}

fn require_addresses(from: &str, to: &str) -> Result<(), ApiError> {
    if from.trim().is_empty() || to.trim().is_empty() {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "a sender and one recipient are required",
        ));
    }
    Ok(())
}
