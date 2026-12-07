//! Text-only send operations for applications using the Resend or Twilio SDK.
use axum::{
    Form, Json, Router,
    extract::{
        Path, State,
        rejection::{FormRejection, JsonRejection, PathRejection},
    },
    http::{StatusCode, Version},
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
    payload: Result<Form<TwilioSms>, FormRejection>,
) -> Result<Response, ApiError> {
    let Path((id, generation, _account)) = path.map_err(invalid_path)?;
    let Form(sms) = payload.map_err(|error| ApiError::new(error.status(), error.body_text()))?;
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
