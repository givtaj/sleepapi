//! An in-process simulated sender. Each run owns a finite, ordered sequence.
//! Native sends block for the configured delay. Give each independent worker
//! or channel its own run when its sequence must advance independently.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::fmt;

mod wire;

#[cfg(any(test, target_arch = "wasm32"))]
mod service;
#[cfg(all(target_os = "wasi", target_env = "p2"))]
mod wasi_http;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod web;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Email {
    pub to: String,
    pub subject: String,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Sms {
    pub to: String,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "channel", content = "message", rename_all = "lowercase")]
pub enum Message {
    Email(Email),
    Sms(Sms),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fixture {
    pub body: String,
    #[serde(default = "json_content_type")]
    pub content_type: String,
    #[serde(default, deserialize_with = "wire::headers")]
    pub headers: BTreeMap<String, String>,
}

fn json_content_type() -> String {
    "application/json".into()
}
fn default_delay() -> u64 {
    400
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case", from = "wire::WireFault")]
pub enum Fault {
    ConnectionDrop,
    AcceptThenDrop,
    TruncatedResponse { after_bytes: usize },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub status_code: u16,
    #[serde(default = "default_delay")]
    pub duration_ms: u64,
    #[serde(
        default,
        deserialize_with = "wire::optional_object",
        skip_serializing_if = "Option::is_none"
    )]
    pub fixture: Option<Fixture>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fault: Option<Fault>,
}

impl Step {
    /// A response with no artificial delay.
    pub fn response(status: u16) -> Self {
        Self {
            status_code: status,
            duration_ms: 0,
            fixture: None,
            fault: None,
        }
    }

    pub fn accept_then_drop() -> Self {
        Self {
            fault: Some(Fault::AcceptThenDrop),
            ..Self::response(202)
        }
    }

    pub fn delay_ms(mut self, ms: u64) -> Self {
        self.duration_ms = ms;
        self
    }

    fn fixture_mut(&mut self) -> &mut Fixture {
        self.fixture.get_or_insert_with(|| Fixture {
            body: "null".into(),
            content_type: json_content_type(),
            headers: BTreeMap::new(),
        })
    }

    pub fn json(mut self, value: Value) -> Self {
        self.fixture_mut().body = value.to_string();
        self
    }

    pub fn retry_after(mut self, seconds: u32) -> Self {
        self.fixture_mut()
            .headers
            .insert("retry-after".into(), seconds.to_string());
        self
    }

    fn validate(&self) -> Result<(), SendError> {
        let status = self.status_code;
        if !(200..=599).contains(&status)
            || matches!(status, 204 | 205 | 206 | 226 | 304 | 407 | 416 | 426)
        {
            return Err(SendError::Invalid("unsupported simulated HTTP status"));
        }
        if self.duration_ms > 30_000 {
            return Err(SendError::Invalid("duration_ms exceeds 30000"));
        }
        if matches!(self.fault, Some(Fault::TruncatedResponse { .. })) {
            return Err(SendError::Invalid(
                "truncated_response requires the native HTTP transport",
            ));
        }
        if self.fault == Some(Fault::AcceptThenDrop) && !(200..300).contains(&status) {
            return Err(SendError::Invalid("accept_then_drop requires a 2xx status"));
        }
        if let Some(fixture) = &self.fixture {
            let media = fixture
                .content_type
                .strip_suffix("; charset=utf-8")
                .unwrap_or(&fixture.content_type);
            if fixture.body.len() > 4096
                || !matches!(media, "application/json" | "application/xml" | "text/plain")
            {
                return Err(SendError::Invalid(
                    "unsupported fixture size or content type",
                ));
            }
            let mut names = std::collections::BTreeSet::new();
            for (name, value) in &fixture.headers {
                let name = name.to_ascii_lowercase();
                if !matches!(
                    name.as_str(),
                    "retry-after" | "cache-control" | "www-authenticate" | "x-request-id" | "allow"
                ) || !names.insert(name)
                    || value.len() > 256
                    || !value.bytes().all(|b| (32..=126).contains(&b))
                {
                    return Err(SendError::Invalid("unsupported fixture header"));
                }
            }
        }
        Ok(())
    }

    fn reply(&self) -> Reply {
        let mut reply = Reply::json(
            self.status_code,
            json!({"simulated":true,"status_code":self.status_code}),
        );
        match self.status_code {
            429 | 503 => {
                reply.headers.insert("retry-after".into(), "1".into());
            }
            401 => {
                reply.headers.insert(
                    "www-authenticate".into(),
                    "Bearer realm=\"sleepapi\"".into(),
                );
            }
            405 => {
                reply.headers.insert("allow".into(), "GET".into());
            }
            _ => {}
        }
        if let Some(fixture) = &self.fixture {
            reply.body.clone_from(&fixture.body);
            reply
                .headers
                .insert("content-type".into(), fixture.content_type.clone());
            reply.headers.extend(
                fixture
                    .headers
                    .iter()
                    .map(|(k, v)| (k.to_ascii_lowercase(), v.clone())),
            );
        }
        reply
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Reply {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: String,
}

impl Reply {
    fn json(status: u16, value: Value) -> Self {
        Self {
            status,
            headers: BTreeMap::from([("content-type".into(), json_content_type())]),
            body: value.to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendError {
    Exhausted,
    LostReply,
    Invalid(&'static str),
}

impl fmt::Display for SendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Exhausted => "sequence exhausted",
            Self::LostReply => "connection closed before response headers",
            Self::Invalid(message) => message,
        })
    }
}
impl std::error::Error for SendError {}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Attempt {
    pub attempt: usize,
    pub status: u16,
    #[serde(flatten)]
    pub message: Message,
}

#[derive(Clone, Debug, Serialize)]
pub struct Receipt {
    pub attempt: usize,
    pub sequence_step: usize,
    pub selected_status_code: u16,
    pub generation: u64,
    pub method: &'static str,
    pub requested_duration_ms: u64,
    pub outcome: &'static str,
    pub elapsed_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fault: Option<Fault>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider_accepted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub injection_stage: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub injected_body_bytes: Option<usize>,
}

pub struct MessageRun {
    sequence: Vec<Step>,
    cursor: usize,
    attempts: VecDeque<Attempt>,
    receipts: VecDeque<Receipt>,
}

impl MessageRun {
    pub fn new(sequence: Vec<Step>) -> Result<Self, SendError> {
        if !(1..=64).contains(&sequence.len()) {
            return Err(SendError::Invalid("sequence must contain 1 to 64 steps"));
        }
        for step in &sequence {
            step.validate()?;
        }
        Ok(Self {
            sequence,
            cursor: 0,
            attempts: VecDeque::new(),
            receipts: VecDeque::new(),
        })
    }

    pub fn attempts(&self) -> &VecDeque<Attempt> {
        &self.attempts
    }
    pub fn receipts(&self) -> &VecDeque<Receipt> {
        &self.receipts
    }

    fn reserve(&mut self, message: Message) -> Result<usize, SendError> {
        let step = self.sequence.get(self.cursor).ok_or(SendError::Exhausted)?;
        self.cursor += 1;
        if self.attempts.len() == 32 {
            self.attempts.pop_front();
            self.receipts.pop_front();
        }
        let attempt = self.cursor;
        self.attempts.push_back(Attempt {
            attempt,
            status: step.status_code,
            message,
        });
        self.receipts.push_back(Receipt {
            attempt,
            sequence_step: attempt,
            selected_status_code: step.status_code,
            generation: 1,
            method: "portable",
            requested_duration_ms: step.duration_ms,
            outcome: "pending",
            elapsed_ms: None,
            fault: step.fault,
            provider_accepted: None,
            injection_stage: None,
            injected_body_bytes: None,
        });
        Ok(attempt)
    }

    fn finish(&mut self, attempt: usize, elapsed_ms: f64, cancelled: bool) {
        let Some(receipt) = self
            .receipts
            .iter_mut()
            .find(|r| r.attempt == attempt && r.outcome == "pending")
        else {
            return;
        };
        receipt.elapsed_ms = Some(elapsed_ms);
        receipt.outcome = if cancelled {
            "handler_cancelled"
        } else if let Some(fault) = receipt.fault {
            receipt.provider_accepted = Some(fault == Fault::AcceptThenDrop);
            receipt.injection_stage = Some("before_headers");
            receipt.injected_body_bytes = Some(0);
            "fault_injected"
        } else {
            "completed"
        };
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    fn send(&mut self, message: Message) -> Result<Reply, SendError> {
        let attempt = self.reserve(message)?;
        let step = &self.sequence[attempt - 1];
        let start = std::time::Instant::now();
        if step.duration_ms > 0 {
            std::thread::sleep(std::time::Duration::from_millis(step.duration_ms));
        }
        let result = if step.fault.is_some() {
            Err(SendError::LostReply)
        } else {
            Ok(step.reply())
        };
        self.finish(attempt, start.elapsed().as_secs_f64() * 1000.0, false);
        result
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn send_email(&mut self, message: Email) -> Result<Reply, SendError> {
        self.send(Message::Email(message))
    }
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn send_sms(&mut self, message: Sms) -> Result<Reply, SendError> {
        self.send(Message::Sms(message))
    }
}
