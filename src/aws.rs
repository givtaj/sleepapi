//! Send operations for applications using an AWS SDK: `SendEmail` of SES
//! version 2, and `Publish` of SNS to a phone number.
//!
//! As on the other provider routes, fields that SleepAPI does not capture are
//! ignored. The request's signature is not checked.
use std::collections::HashMap;

use axum::{
    Json, Router,
    body::Body,
    extract::{FromRequest, Path, Request, State, rejection::PathRejection},
    http::{HeaderValue, StatusCode, Version, header},
    response::{IntoResponse, Response},
    routing::{MethodRouter, post},
};
use serde::Deserialize;
use serde_json::json;

use crate::{
    AppState, Object,
    error::{ApiError, ErrorDetails, with_retry_after},
    providers::{invalid_path, read_form},
    runs::{
        Connection, Email, IdempotencyKey, Message, OwnAnswer, Recipients, Sms, execute_attempt,
        parse_generation,
    },
};

#[derive(Clone, Copy)]
enum Service {
    /// JSON in, JSON out.
    Ses,
    /// A form in, XML out.
    Sns,
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/runs/{id}/providers/{generation}/ses/v2/email/outbound-emails",
            route(Service::Ses),
        )
        // The JavaScript SDK adds a slash to the address, and Python's does not.
        .route("/runs/{id}/providers/{generation}/sns", route(Service::Sns))
        .route(
            "/runs/{id}/providers/{generation}/sns/",
            route(Service::Sns),
        )
}

fn route(service: Service) -> MethodRouter<AppState> {
    post(
        async move |State(state): State<AppState>,
                    path: Result<Path<(String, String)>, PathRejection>,
                    version: Version,
                    connection: Connection,
                    request: Request| {
            match send(service, state, path, version, connection, request).await {
                Ok(response) => service.answer(response),
                Err(refusal) => service.refuse(refusal),
            }
        },
    )
}

async fn send(
    service: Service,
    state: AppState,
    path: Result<Path<(String, String)>, PathRejection>,
    version: Version,
    connection: Connection,
    request: Request,
) -> Result<Response, ApiError> {
    let Path((id, generation)) = path.map_err(invalid_path)?;
    let generation = parse_generation(&generation)?;
    let key = IdempotencyKey::read(request.headers());
    let message = match service {
        Service::Ses => email(request, &state).await,
        Service::Sns => sms(request, &state).await,
    };
    // AWS refuses invalid content with 400.
    let message = message.map_err(|error| match error.status {
        StatusCode::UNPROCESSABLE_ENTITY => invalid(error.message()),
        _ => error,
    })?;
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

fn invalid(message: &str) -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, message)
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct SendEmail {
    from_email_address: Option<String>,
    #[serde(default)]
    destination: Destination,
    reply_to_addresses: Option<Vec<String>>,
    content: Content,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Destination {
    to_addresses: Option<Vec<String>>,
    cc_addresses: Option<Vec<String>>,
    bcc_addresses: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Content {
    simple: Option<Simple>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Simple {
    subject: Text,
    body: SimpleBody,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct SimpleBody {
    text: Option<Text>,
    html: Option<Text>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Text {
    data: String,
}

async fn email(request: Request, state: &AppState) -> Result<Message, ApiError> {
    let Json(Object(email)) = Json::<Object<SendEmail>>::from_request(request, state).await?;
    let Some(content) = email.content.simple else {
        return Err(invalid(
            "SleepAPI accepts only Content.Simple, no raw or template content",
        ));
    };
    let recipients = |addresses: Vec<String>| Recipients::Many(addresses).compact();
    let to = email
        .destination
        .to_addresses
        .filter(|addresses| !addresses.is_empty())
        .ok_or_else(|| invalid("SleepAPI needs an address in Destination.ToAddresses"))?;
    let message = Message::Email(Email {
        from: email.from_email_address,
        to: recipients(to),
        subject: content.subject.data,
        text: content.body.text.map(|text| text.data),
        html: content.body.html.map(|html| html.data),
        cc: email.destination.cc_addresses.map(recipients),
        bcc: email.destination.bcc_addresses.map(recipients),
        reply_to: email.reply_to_addresses.map(recipients),
    });
    message.validate()?;
    Ok(message)
}

async fn sms(request: Request, state: &AppState) -> Result<Message, ApiError> {
    let mut fields: HashMap<String, String> =
        read_form(request, state).await?.into_iter().collect();
    if fields
        .get("Action")
        .is_none_or(|action| action != "Publish")
    {
        return Err(invalid("SleepAPI accepts only the SNS action Publish"));
    }
    if fields.contains_key("TopicArn") || fields.contains_key("TargetArn") {
        return Err(invalid(
            "SleepAPI accepts Publish only to a PhoneNumber, not to a TopicArn or TargetArn",
        ));
    }
    let to = fields
        .remove("PhoneNumber")
        .filter(|to| !to.trim().is_empty())
        .ok_or_else(|| invalid("PhoneNumber is required"))?;
    let text = fields
        .remove("Message")
        .ok_or_else(|| invalid("Message is required"))?;
    Ok(Message::Sms(Sms {
        from: None,
        messaging_service_sid: None,
        to,
        text: Some(text),
        media_urls: Vec::new(),
        content_sid: None,
    }))
}

impl Service {
    /// Puts AWS's answer in place of SleepAPI's own. An answer from the script stays.
    fn answer(self, mut response: Response) -> Response {
        let Some(OwnAnswer(message_id)) = response.extensions_mut().remove() else {
            return response;
        };
        let status = response.status();
        let body = if status.is_success() {
            self.accepted(&message_id)
        } else {
            let message = ErrorDetails::simulated(status).message;
            self.error(status, self.error_name(status), &message)
        };
        self.with_body(response, body)
    }

    /// A refusal by SleepAPI itself has AWS's shape, so that the SDK shows its
    /// sentence, and SleepAPI's own name.
    fn refuse(self, ApiError { status, error }: ApiError) -> Response {
        let name = error.reason.unwrap_or(error.code);
        let body = self.error(status, name, &error.message);
        self.with_body(with_retry_after(status.into_response()), body)
    }

    /// The name that AWS documents for the status, for the operation or in its
    /// list of common errors.
    fn error_name(self, status: StatusCode) -> &'static str {
        match (self, status.as_u16()) {
            (_, 401) => "NotAuthorized",
            (_, 503) => "ServiceUnavailable",
            (Service::Ses, 403) => "AccessDeniedException",
            (Service::Ses, 404) => "NotFoundException",
            (Service::Ses, 408) => "RequestTimeoutException",
            (Service::Ses, 413) => "RequestEntityTooLargeException",
            (Service::Ses, 429) => "TooManyRequestsException",
            (Service::Ses, 500..) => "InternalFailure",
            (Service::Ses, _) => "BadRequestException",
            (Service::Sns, 403) => "AuthorizationError",
            (Service::Sns, 404) => "NotFound",
            (Service::Sns, 429) => "Throttled",
            (Service::Sns, 500..) => "InternalError",
            (Service::Sns, _) => "InvalidParameter",
        }
    }

    fn accepted(self, message_id: &str) -> String {
        match self {
            Service::Ses => json!({ "MessageId": message_id }).to_string(),
            Service::Sns => format!(
                "<PublishResponse xmlns=\"http://sns.amazonaws.com/doc/2010-03-31/\">\
                 <PublishResult><MessageId>{message_id}</MessageId></PublishResult></PublishResponse>"
            ),
        }
    }

    fn error(self, status: StatusCode, name: &str, message: &str) -> String {
        match self {
            Service::Ses => json!({ "__type": name, "message": message }).to_string(),
            Service::Sns => {
                let fault = if status.is_server_error() {
                    "Receiver"
                } else {
                    "Sender"
                };
                let message = message.replace('&', "&amp;").replace('<', "&lt;");
                format!(
                    "<ErrorResponse xmlns=\"http://sns.amazonaws.com/doc/2010-03-31/\">\
                     <Error><Type>{fault}</Type><Code>{name}</Code><Message>{message}</Message></Error></ErrorResponse>"
                )
            }
        }
    }

    fn with_body(self, mut response: Response, body: String) -> Response {
        *response.body_mut() = Body::from(body);
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static(match self {
                Service::Ses => "application/json",
                Service::Sns => "text/xml",
            }),
        );
        response
    }
}
