//! Simulate outbound email, SMS and HTTP requests in Rust tests.
//!
//! A [`Sim`] has one [`Channel`] per kind of outbound message: [`Email`],
//! [`Sms`] and generic HTTP [`Request`]s (Slack webhooks, callbacks, any other
//! async call to the outside). For each channel you script the replies the
//! "provider" gives, in order, and afterwards assert on what was sent.
//!
//! ```
//! use sleepapi::{Email, Reply, Sim};
//!
//! # #[tokio::main(flavor = "current_thread")]
//! # async fn main() {
//! let sim = Sim::new();
//! sim.email()
//!     .reply(Reply::status(429).retry_after(1))
//!     .reply(Reply::ok().json(serde_json::json!({ "id": "msg_1" })));
//!
//! let email = Email::new("ada@example.test", "Welcome").text("Hello Ada");
//! let first = sim.email().send(email.clone()).await.unwrap();
//! assert_eq!(first.status, 429);
//! assert_eq!(first.retry_after(), Some(std::time::Duration::from_secs(1)));
//! assert!(sim.email().send(email).await.unwrap().is_success());
//!
//! assert_eq!(sim.email().sent().len(), 2);
//! # }
//! ```
//!
//! The types here are deliberately provider-neutral, so the same simulator
//! stands in for SES, Twilio, Bandwidth, Slack and others. Convert your
//! provider's request into these types in the test adapter you inject.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

#[cfg(feature = "server")]
mod server;
#[cfg(feature = "server")]
pub use server::Server;

/// An email, independent of provider.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Email {
    pub from: Option<String>,
    pub to: Vec<String>,
    pub subject: String,
    pub text: Option<String>,
    pub html: Option<String>,
}

impl Email {
    pub fn new(to: impl Into<String>, subject: impl Into<String>) -> Self {
        Self {
            to: vec![to.into()],
            subject: subject.into(),
            ..Self::default()
        }
    }
    pub fn from(mut self, from: impl Into<String>) -> Self {
        self.from = Some(from.into());
        self
    }
    /// Adds another recipient.
    pub fn to(mut self, to: impl Into<String>) -> Self {
        self.to.push(to.into());
        self
    }
    pub fn text(mut self, text: impl Into<String>) -> Self {
        self.text = Some(text.into());
        self
    }
    pub fn html(mut self, html: impl Into<String>) -> Self {
        self.html = Some(html.into());
        self
    }
}

/// A text message, independent of provider.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sms {
    pub from: Option<String>,
    pub to: String,
    pub text: String,
}

impl Sms {
    pub fn new(to: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            from: None,
            to: to.into(),
            text: text.into(),
        }
    }
    pub fn from(mut self, from: impl Into<String>) -> Self {
        self.from = Some(from.into());
        self
    }
}

/// A generic outbound HTTP request, such as a Slack webhook.
/// Header names are stored lowercase.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub method: String,
    pub url: String,
    /// A header that was sent more than once has its values joined with `, `.
    pub headers: BTreeMap<String, String>,
    /// The body as text. For a body that is not text, such as an image, use
    /// [`Request::body_bytes`].
    pub body: String,
    /// The body as it was sent, when `body` can't hold it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    binary: Option<Vec<u8>>,
}

impl Request {
    pub fn new(method: impl Into<String>, url: impl Into<String>) -> Self {
        Self {
            method: method.into().to_ascii_uppercase(),
            url: url.into(),
            ..Self::default()
        }
    }
    pub fn get(url: impl Into<String>) -> Self {
        Self::new("GET", url)
    }
    pub fn post(url: impl Into<String>) -> Self {
        Self::new("POST", url)
    }
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers
            .insert(name.into().to_ascii_lowercase(), value.into());
        self
    }
    pub fn body(mut self, body: impl Into<String>) -> Self {
        self.body = body.into();
        self.binary = None;
        self
    }
    /// The body exactly as it was sent, also when it is not text.
    pub fn body_bytes(&self) -> &[u8] {
        self.binary.as_deref().unwrap_or(self.body.as_bytes())
    }
    /// Sets a JSON body and `content-type: application/json`.
    pub fn json(self, value: &impl Serialize) -> Self {
        let body = serde_json::to_string(value).expect("serializable JSON body");
        self.header("content-type", "application/json").body(body)
    }
    /// Parses the body as JSON, for assertions.
    pub fn body_json(&self) -> Option<Value> {
        serde_json::from_str(&self.body).ok()
    }
}

/// A scripted provider reply. Build one per expected send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    status: u16,
    headers: BTreeMap<String, String>,
    body: String,
    delay: Duration,
    lost: bool,
}

impl Reply {
    /// Any HTTP status, for example 202, 429 or 500.
    pub fn status(status: u16) -> Self {
        Self {
            status,
            headers: BTreeMap::new(),
            body: String::new(),
            delay: Duration::ZERO,
            lost: false,
        }
    }
    /// 200 OK.
    pub fn ok() -> Self {
        Self::status(200)
    }
    /// The provider accepts the message, but the reply never reaches the
    /// sender: the send is captured and the caller gets [`Error::ReplyLost`].
    pub fn lost() -> Self {
        Self {
            lost: true,
            ..Self::status(202)
        }
    }
    /// Waits this long before replying. Works with `tokio::time::pause`.
    pub fn delay(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }
    pub fn delay_ms(self, ms: u64) -> Self {
        self.delay(Duration::from_millis(ms))
    }
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers
            .insert(name.into().to_ascii_lowercase(), value.into());
        self
    }
    /// Sets the `retry-after` header in seconds.
    pub fn retry_after(self, seconds: u64) -> Self {
        self.header("retry-after", seconds.to_string())
    }
    pub fn body(mut self, body: impl Into<String>) -> Self {
        self.body = body.into();
        self
    }
    /// Sets a JSON body and `content-type: application/json`.
    pub fn json(self, value: Value) -> Self {
        self.header("content-type", "application/json")
            .body(value.to_string())
    }
}

/// What the caller gets back from a send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    /// Lowercase header names.
    pub headers: BTreeMap<String, String>,
    pub body: String,
}

impl Response {
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }
    /// The `retry-after` header, when it is a number of seconds.
    pub fn retry_after(&self) -> Option<Duration> {
        self.header("retry-after")?
            .trim()
            .parse()
            .ok()
            .map(Duration::from_secs)
    }
    pub fn json<T: serde::de::DeserializeOwned>(&self) -> serde_json::Result<T> {
        serde_json::from_str(&self.body)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The scripted reply was [`Reply::lost`]. The message was still captured.
    ReplyLost,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReplyLost => f.write_str("connection closed before the reply arrived"),
        }
    }
}

impl std::error::Error for Error {}

struct State<T> {
    script: VecDeque<Reply>,
    sent: Vec<T>,
}

/// Scripted replies and captured sends for one kind of message.
/// Cloning is cheap and clones share state, so you can hand one to your app.
pub struct Channel<T> {
    state: Arc<Mutex<State<T>>>,
}

impl<T> Clone for Channel<T> {
    fn clone(&self) -> Self {
        Self {
            state: Arc::clone(&self.state),
        }
    }
}

impl<T> Default for Channel<T> {
    fn default() -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                script: VecDeque::new(),
                sent: Vec::new(),
            })),
        }
    }
}

impl<T> fmt::Debug for Channel<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = self.lock();
        f.debug_struct("Channel")
            .field("scripted", &state.script.len())
            .field("sent", &state.sent.len())
            .finish()
    }
}

impl<T> Channel<T> {
    fn lock(&self) -> MutexGuard<'_, State<T>> {
        // A panicking test thread must not hide what was captured.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl<T: Clone> Channel<T> {
    /// Queues the reply for the next unanswered send. Sends beyond the
    /// script get `200 OK` with an empty body.
    pub fn reply(&self, reply: Reply) -> &Self {
        self.lock().script.push_back(reply);
        self
    }

    /// Captures the message, waits any scripted delay, then returns the
    /// scripted reply.
    pub async fn send(&self, message: impl Into<T>) -> Result<Response, Error> {
        let reply = {
            let mut state = self.lock();
            state.sent.push(message.into());
            state.script.pop_front().unwrap_or_else(Reply::ok)
        };
        if !reply.delay.is_zero() {
            tokio::time::sleep(reply.delay).await;
        }
        if reply.lost {
            return Err(Error::ReplyLost);
        }
        Ok(Response {
            status: reply.status,
            headers: reply.headers,
            body: reply.body,
        })
    }

    /// Every message sent so far, in order, including retries.
    pub fn sent(&self) -> Vec<T> {
        self.lock().sent.clone()
    }

    /// The most recent message sent.
    pub fn last(&self) -> Option<T> {
        self.lock().sent.last().cloned()
    }

    /// How many scripted replies have not been used yet.
    pub fn remaining(&self) -> usize {
        self.lock().script.len()
    }
}

/// One simulator per test. Cloning is cheap and clones share state.
#[derive(Clone, Debug, Default)]
pub struct Sim {
    email: Channel<Email>,
    sms: Channel<Sms>,
    request: Channel<Request>,
}

impl Sim {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn email(&self) -> Channel<Email> {
        self.email.clone()
    }
    pub fn sms(&self) -> Channel<Sms> {
        self.sms.clone()
    }
    /// Generic HTTP requests, such as Slack webhooks. With the `server`
    /// feature, requests to [`Sim::serve`] land here too.
    pub fn request(&self) -> Channel<Request> {
        self.request.clone()
    }
}
