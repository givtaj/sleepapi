//! Bounded in-memory recovery sequences. All state transitions are synchronous;
//! no lock is held while waiting or serializing an HTTP response.
use std::{
    collections::{HashMap, VecDeque},
    fs::File,
    hash::{BuildHasher, DefaultHasher, Hash, Hasher, RandomState},
    io::{self, Read},
    path::Path as FilePath,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

use axum::{
    Extension, Json, Router,
    extract::{
        ConnectInfo, Path, State,
        rejection::{JsonRejection, PathRejection},
    },
    http::{HeaderMap, HeaderValue, StatusCode, Version, header},
    response::{IntoResponse, Response},
    routing::{MethodRouter, get, post},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::{
    AppState, WaitMethod, default_duration,
    error::{ApiError, ErrorDetails, validate_simulated_status, with_simulation_headers},
    json_object::{self, Object},
    providers::resend_error,
    transport::{self, FaultConnection},
};

const MAX_RUNS: usize = 64;
const MAX_SEQUENCE_STEPS: usize = 64;
const MAX_ATTEMPTS_PER_RUN: u64 = 1024;
const MAX_RECEIPTS_PER_RUN: usize = 32;
const MAX_RECIPIENTS: usize = 50;
const DEFAULT_TTL_MS: u64 = 300_000;
const MAX_TTL_MS: u64 = 3_600_000;
/// Far above 64 runs of the 8 KiB that `POST /runs` accepts for each.
const MAX_RUNS_FILE_BYTES: u64 = 1024 * 1024;
const MAX_RUN_ID_CHARS: usize = 64;
pub(crate) const IDEMPOTENCY_KEY: &str = "idempotency-key";

#[derive(Default)]
pub(crate) struct RunStore {
    runs: HashMap<String, Run>,
}

struct Run {
    generation: u64,
    attempts_started: u64,
    generation_attempts: usize,
    /// `None` for a prepared run that lasts until deletion or process exit.
    ttl_ms: Option<u64>,
    expires_at: Option<Instant>,
    sequence: Vec<Step>,
    receipts: VecDeque<Receipt>,
    /// The current generation's idempotency keys, by fingerprint.
    keys: HashMap<u64, KeyUse>,
}

/// The `Idempotency-Key` of a request. A key can hold personal data, so only
/// its fingerprint is kept.
#[derive(Clone, Copy)]
pub(crate) struct IdempotencyKey {
    key: u64,
    /// The fingerprint of the request body, on a route whose provider documents
    /// keys. Other routes only record the key.
    pub(crate) body: Option<u64>,
}

impl IdempotencyKey {
    pub(crate) fn read(headers: &HeaderMap) -> Option<Self> {
        let key = headers.get(IDEMPOTENCY_KEY).filter(|key| !key.is_empty())?;
        Some(IdempotencyKey {
            key: fingerprint(key),
            body: None,
        })
    }
}

/// Equal JSON values have the same fingerprint, whatever the order of their fields.
pub(crate) fn fingerprint(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

struct KeyUse {
    first_attempt: usize,
    /// Unfinished attempts that carry the key, on a route that checks it.
    running: usize,
    accepted: Option<Accepted>,
}

/// The one email sent with a key. Its answer comes from the attempt's step.
#[derive(Clone, Copy)]
struct Accepted {
    attempt: usize,
    body: u64,
    elapsed_ms: f64,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Step {
    status_code: u16,
    #[serde(default = "default_duration")]
    duration_ms: u64,
    #[serde(default)]
    method: WaitMethod,
    #[serde(
        default,
        deserialize_with = "json_object::optional",
        skip_serializing_if = "Option::is_none"
    )]
    fixture: Option<crate::fixtures::Fixture>,
    #[serde(
        default,
        deserialize_with = "json_object::optional",
        skip_serializing_if = "Option::is_none"
    )]
    fault: Option<Fault>,
}

impl Step {
    fn is_success(&self) -> bool {
        (200..300).contains(&self.status_code)
            && !matches!(self.fault, Some(Fault::ConnectionDrop {}))
    }

    /// Answers with Resend's conflict instead of the scripted success. Only the
    /// wait stays.
    fn refuse(&mut self, name: &str, message: &str) {
        let status = StatusCode::CONFLICT;
        self.status_code = status.as_u16();
        self.fixture = Some(crate::fixtures::Fixture::json(&resend_error(
            status, name, message,
        )));
        self.fault = None;
    }
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Fault {
    ConnectionDrop {},
    AcceptThenDrop {},
    TruncatedResponse { after_bytes: usize },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateRun {
    #[serde(deserialize_with = "json_object::list")]
    sequence: Vec<Step>,
    #[serde(default = "default_ttl")]
    ttl_ms: u64,
}

fn default_ttl() -> u64 {
    DEFAULT_TTL_MS
}

/// The `SLEEPAPI_RUNS_FILE` document.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RunsFile {
    #[serde(deserialize_with = "json_object::list")]
    runs: Vec<PreparedRun>,
}

/// A `POST /runs` body with a chosen identifier. Without `ttl_ms` it does not expire.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PreparedRun {
    run_id: String,
    #[serde(deserialize_with = "json_object::list")]
    sequence: Vec<Step>,
    #[serde(default)]
    ttl_ms: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GenerationRequest {
    generation: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SendRequest<M> {
    generation: u64,
    message: Object<M>,
}

/// One address, or a list of addresses. A single address is captured as a string.
#[derive(Deserialize, Serialize)]
#[serde(untagged)]
pub(crate) enum Recipients {
    One(String),
    Many(Vec<String>),
}

impl Recipients {
    /// Captures a one-item list as a string, the shape used before lists were accepted.
    pub(crate) fn compact(self) -> Self {
        match self {
            Recipients::Many(mut addresses) if addresses.len() == 1 => {
                Recipients::One(addresses.pop().expect("one address"))
            }
            recipients => recipients,
        }
    }

    fn addresses(&self) -> &[String] {
        match self {
            Recipients::One(address) => std::slice::from_ref(address),
            Recipients::Many(addresses) => addresses,
        }
    }

    pub(crate) fn validate(&self, field: &str, allow_empty: bool) -> Result<(), ApiError> {
        let addresses = self.addresses();
        if (!allow_empty && addresses.is_empty())
            || addresses.len() > MAX_RECIPIENTS
            || addresses.iter().any(|address| address.trim().is_empty())
        {
            return Err(ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("{field} must contain 1..={MAX_RECIPIENTS} non-empty addresses"),
            ));
        }
        Ok(())
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Email {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) from: Option<String>,
    pub(crate) to: Recipients,
    pub(crate) subject: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) html: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) cc: Option<Recipients>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) bcc: Option<Recipients>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) reply_to: Option<Recipients>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Sms {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) messaging_service_sid: Option<String>,
    pub(crate) to: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) text: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) media_urls: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) content_sid: Option<String>,
}

#[derive(Serialize)]
#[serde(tag = "channel", content = "message", rename_all = "lowercase")]
pub(crate) enum Message {
    Email(Email),
    Sms(Sms),
}

impl Message {
    /// Checks the content every channel needs, whichever route submitted it.
    pub(crate) fn validate(&self) -> Result<(), ApiError> {
        let missing = match self {
            Message::Email(email) => {
                email.to.validate("to", false)?;
                for (field, recipients) in [
                    ("cc", &email.cc),
                    ("bcc", &email.bcc),
                    ("reply_to", &email.reply_to),
                ] {
                    if let Some(recipients) = recipients {
                        recipients.validate(field, true)?;
                    }
                }
                email.text.is_none() && email.html.is_none()
            }
            Message::Sms(sms) => {
                sms.text.is_none() && sms.media_urls.is_empty() && sms.content_sid.is_none()
            }
        };
        if missing {
            return Err(ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                match self {
                    Message::Email(_) => "an email requires text or html",
                    Message::Sms(_) => "an SMS requires text, a media URL or a content SID",
                },
            ));
        }
        Ok(())
    }

    fn channel(&self) -> &'static str {
        match self {
            Message::Email(_) => "email",
            Message::Sms(_) => "sms",
        }
    }
}

#[derive(Serialize)]
struct CapturedMessage<'a> {
    attempt: usize,
    status: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    idempotency_key_first_used_by: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    replays_attempt: Option<usize>,
    #[serde(flatten)]
    message: &'a Message,
}

#[derive(Clone, Serialize)]
struct Receipt {
    generation: u64,
    attempt: usize,
    sequence_step: usize,
    selected_status_code: u16,
    method: WaitMethod,
    requested_duration_ms: u64,
    outcome: Outcome,
    elapsed_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fault: Option<Fault>,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider_accepted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    injection_stage: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    injected_body_bytes: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    idempotency_key_first_used_by: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    replays_attempt: Option<usize>,
    // Shares the receipt's admission, generation, and eviction lifetime.
    // Only the messages endpoint exposes request content.
    #[serde(skip)]
    message: Option<Arc<Message>>,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Pending,
    Completed,
    HandlerCancelled,
    WaitFailed,
    FaultInjected,
}

#[derive(Serialize)]
struct Summary {
    run_id: String,
    generation: u64,
    attempts_started: u64,
    generation_attempts: usize,
    ttl_ms: Option<u64>,
    expires_in_ms: Option<u64>,
    sequence: Vec<Step>,
    retained_receipts: usize,
}

impl Run {
    fn new(sequence: Vec<Step>, ttl_ms: Option<u64>, now: Instant) -> Self {
        Run {
            generation: 1,
            attempts_started: 0,
            generation_attempts: 0,
            ttl_ms,
            expires_at: ttl_ms.map(|ttl_ms| now + Duration::from_millis(ttl_ms)),
            sequence,
            receipts: VecDeque::new(),
            keys: HashMap::new(),
        }
    }

    fn summary(&self, id: &str, now: Instant) -> Summary {
        Summary {
            run_id: id.into(),
            generation: self.generation,
            attempts_started: self.attempts_started,
            generation_attempts: self.generation_attempts,
            ttl_ms: self.ttl_ms,
            expires_in_ms: self
                .expires_at
                .map(|expires_at| expires_at.saturating_duration_since(now).as_millis() as u64),
            sequence: self.sequence.clone(),
            retained_receipts: self.receipts.len(),
        }
    }

    fn check_generation(&self, generation: u64) -> Result<(), ApiError> {
        if self.generation != generation {
            return Err(ApiError::conflict(
                "stale_generation",
                "stale generation; inspect the run before retrying",
            ));
        }
        Ok(())
    }

    /// Lists a request that came after the last step, with the 409 that it gets.
    /// The run's counters stay as they are.
    fn list_refused(&mut self, key: Option<IdempotencyKey>, message: Option<Message>) {
        let last = self.receipts.back().map_or(0, |receipt| receipt.attempt);
        if self.receipts.len() == MAX_RECEIPTS_PER_RUN {
            // One is enough here: a loop must not push out what the script answered.
            if last > self.sequence.len() {
                return;
            }
            self.receipts.pop_front();
        }
        let attempt = last + 1;
        let first_used_by = key.map(|IdempotencyKey { key, .. }| {
            let new = KeyUse {
                first_attempt: attempt,
                running: 0,
                accepted: None,
            };
            self.keys.entry(key).or_insert(new).first_attempt
        });
        self.receipts.push_back(Receipt {
            generation: self.generation,
            attempt,
            sequence_step: attempt,
            selected_status_code: StatusCode::CONFLICT.as_u16(),
            method: WaitMethod::default(),
            requested_duration_ms: 0,
            outcome: Outcome::Completed,
            elapsed_ms: Some(0.0),
            fault: None,
            provider_accepted: None,
            injection_stage: None,
            injected_body_bytes: None,
            idempotency_key_first_used_by: first_used_by,
            replays_attempt: None,
            message: message.map(Arc::new),
        });
    }
}

impl RunStore {
    /// Creates the runs listed in a runs file, validated as `POST /runs` would
    /// validate them. Any problem is returned so that startup stops.
    pub(crate) fn load(path: &FilePath, max_duration_ms: u64) -> io::Result<Self> {
        let invalid = |message: String| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("invalid SLEEPAPI_RUNS_FILE {}: {message}", path.display()),
            )
        };
        let mut bytes = Vec::new();
        File::open(path)
            .and_then(|file| file.take(MAX_RUNS_FILE_BYTES + 1).read_to_end(&mut bytes))
            .map_err(|error| read_error(path, error))?;
        if bytes.len() as u64 > MAX_RUNS_FILE_BYTES {
            return Err(invalid("the file is larger than 1 MiB".into()));
        }
        // Some Windows editors and PowerShell 5 start UTF-8 files with a byte order mark.
        let json = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
        let Object(file) = serde_json::from_slice::<Object<RunsFile>>(json)
            .map_err(|error| invalid(error.to_string()))?;
        if file.runs.len() > MAX_RUNS {
            return Err(invalid(format!(
                "the file has {} runs; the limit is {MAX_RUNS}",
                file.runs.len()
            )));
        }
        let now = Instant::now();
        let mut store = RunStore::default();
        let mut ids = Vec::with_capacity(file.runs.len());
        for (index, run) in file.runs.into_iter().enumerate() {
            let context = |message: &str| invalid(format!("runs[{index}]: {message}"));
            validate_run_id(&run.run_id).map_err(|message| context(&message))?;
            if store.runs.contains_key(&run.run_id) {
                return Err(context(&format!(
                    "run_id {:?} appears more than once",
                    run.run_id
                )));
            }
            let context =
                |message: &str| invalid(format!("runs[{index}] {:?}: {message}", run.run_id));
            validate_sequence_length(run.sequence.len())
                .and_then(|()| run.ttl_ms.map_or(Ok(()), validate_ttl))
                .map_err(|error| context(error.message()))?;
            for (step_index, step) in run.sequence.iter().enumerate() {
                validate_step(step, max_duration_ms).map_err(|error| {
                    context(&format!("sequence[{step_index}]: {}", error.message()))
                })?;
            }
            ids.push(run.run_id.clone());
            store
                .runs
                .insert(run.run_id, Run::new(run.sequence, run.ttl_ms, now));
        }
        tracing::info!(
            file = %path.display(),
            runs = ?ids,
            "created prepared runs from SLEEPAPI_RUNS_FILE"
        );
        Ok(store)
    }

    /// `run-` and 12 random digits, for a run created with `POST /runs`. std's
    /// `RandomState` gives different numbers in each process, so a restarted
    /// server does not hand out the IDs of the last one. It is not a secure
    /// random source.
    fn new_id(&self) -> String {
        loop {
            let random = RandomState::new().build_hasher().finish();
            let id = format!("run-{}", 100_000_000_000 + random % 900_000_000_000);
            if !self.runs.contains_key(&id) {
                return id;
            }
        }
    }

    fn prune(&mut self, now: Instant) {
        self.runs
            .retain(|_, run| run.expires_at.is_none_or(|expires_at| now < expires_at));
    }

    fn get_mut(&mut self, id: &str) -> Result<&mut Run, ApiError> {
        self.runs
            .get_mut(id)
            .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "run not found or expired"))
    }
}

fn read_error(path: &FilePath, error: io::Error) -> io::Error {
    let hint = match error.kind() {
        io::ErrorKind::NotFound => {
            " In Docker, mount the file into the container and set SLEEPAPI_RUNS_FILE to its path inside the container."
        }
        io::ErrorKind::PermissionDenied => {
            " The Docker image runs as user 65532, so the file must be readable by all users (for example, chmod 644)."
        }
        io::ErrorKind::IsADirectory => {
            " If Docker created this directory, the host path in the bind mount does not exist."
        }
        _ => "",
    };
    io::Error::new(
        error.kind(),
        format!(
            "cannot read SLEEPAPI_RUNS_FILE {}: {error}.{hint}",
            path.display()
        ),
    )
}

/// Chosen identifiers appear in URLs, so they are limited to unreserved
/// characters. `run-<number>` is left to runs created with `POST /runs`.
fn validate_run_id(id: &str) -> Result<(), String> {
    let mut characters = id.chars();
    let valid = characters
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && id.len() <= MAX_RUN_ID_CHARS
        && characters.all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
        });
    if !valid {
        return Err(format!(
            "run_id {id:?} must be 1 to {MAX_RUN_ID_CHARS} letters, digits, '-', '_' or '.', starting with a letter or digit"
        ));
    }
    if id.strip_prefix("run-").is_some_and(|number| {
        !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
    }) {
        return Err(format!(
            "run_id {id:?} has the form SleepAPI uses for runs created with POST /runs; choose another name"
        ));
    }
    Ok(())
}

fn validate_sequence_length(length: usize) -> Result<(), ApiError> {
    if length == 0 || length > MAX_SEQUENCE_STEPS {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "sequence must contain 1..=64 steps",
        ));
    }
    Ok(())
}

fn validate_ttl(ttl_ms: u64) -> Result<(), ApiError> {
    if !(1..=MAX_TTL_MS).contains(&ttl_ms) {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "ttl_ms must be in 1..=3600000",
        ));
    }
    Ok(())
}

fn validate_step(step: &Step, max_duration_ms: u64) -> Result<(), ApiError> {
    let status = validate_simulated_status(step.status_code)?;
    if matches!(step.fault, Some(Fault::AcceptThenDrop {})) && !status.is_success() {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "accept_then_drop requires a supported 2xx status_code",
        ));
    }
    if let Some(fixture) = &step.fixture {
        fixture.validate()?;
    }
    if let Some(Fault::TruncatedResponse { after_bytes }) = step.fault {
        let length = step.fixture.as_ref().map(|fixture| fixture.bytes().len());
        if !length.is_some_and(|length| after_bytes > 0 && after_bytes < length) {
            return Err(ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "truncated_response requires a fixture and 0 < after_bytes < its UTF-8 byte length",
            ));
        }
    }
    if step.duration_ms > max_duration_ms {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("duration_ms must be in 0..={max_duration_ms}"),
        ));
    }
    Ok(())
}

fn lock(store: &Mutex<RunStore>) -> Result<MutexGuard<'_, RunStore>, ApiError> {
    store
        .lock()
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "run state unavailable"))
}

fn path_id(path: Result<Path<String>, PathRejection>) -> Result<String, ApiError> {
    path.map(|Path(id)| id)
        .map_err(|error| ApiError::new(error.status(), error.body_text()))
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/runs", get(limits).post(create))
        .route("/runs/{run_id}", get(inspect).delete(delete))
        .route("/runs/{run_id}/receipts", get(receipts))
        .route("/runs/{run_id}/messages", get(messages))
        .route("/runs/{run_id}/email", message_route(Message::Email))
        .route("/runs/{run_id}/sms", message_route(Message::Sms))
        .route("/runs/{run_id}/attempts", post(attempt))
        .route("/runs/{run_id}/reset", post(reset))
        // A base URL for an unmodified HTTP client: any path, method, query, or
        // body below it is one attempt. The generation is a number or `latest`.
        .route("/runs/{run_id}/http/{generation}", passthrough_route())
        .route("/runs/{run_id}/http/{generation}/", passthrough_route())
        .route(
            "/runs/{run_id}/http/{generation}/{*path}",
            passthrough_route(),
        )
}

fn passthrough_route() -> MethodRouter<AppState> {
    // OPTIONS is left out so a browser preflight never consumes a step.
    let handler = async |State(state): State<AppState>,
                         path: Result<Path<HashMap<String, String>>, PathRejection>,
                         version: Version,
                         connection: Connection,
                         headers: HeaderMap| {
        let Path(params) =
            path.map_err(|error| ApiError::new(error.status(), error.body_text()))?;
        let generation = parse_generation(&params["generation"])?;
        execute_attempt(
            state,
            params["run_id"].clone(),
            version,
            connection,
            generation,
            IdempotencyKey::read(&headers),
            None,
        )
        .await
    };
    get(handler)
        .post(handler)
        .put(handler)
        .patch(handler)
        .delete(handler)
}

/// A path generation: a number pins the attempt to that generation and `latest`
/// follows resets.
pub(crate) fn parse_generation(value: &str) -> Result<Option<u64>, ApiError> {
    if value == "latest" {
        return Ok(None);
    }
    value.parse().map(Some).map_err(|_| {
        ApiError::new(
            StatusCode::BAD_REQUEST,
            "generation must be a positive integer or latest",
        )
    })
}

async fn limits(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let active_runs = {
        let mut store = lock(&state.runs)?;
        store.prune(Instant::now());
        store.runs.len()
    };
    Ok(Json(json!({
        "active_runs": active_runs,
        "limits": declared_limits(),
    })))
}

pub(crate) fn declared_limits() -> Value {
    json!({
            "max_runs": MAX_RUNS,
            "max_sequence_steps": MAX_SEQUENCE_STEPS,
            "max_attempts_per_run": MAX_ATTEMPTS_PER_RUN,
            "max_receipts_per_run": MAX_RECEIPTS_PER_RUN,
            "default_ttl_ms": DEFAULT_TTL_MS,
            "max_ttl_ms": MAX_TTL_MS,
    })
}

async fn create(
    State(state): State<AppState>,
    payload: Result<Json<Object<CreateRun>>, JsonRejection>,
) -> Result<Response, ApiError> {
    let Json(Object(request)) = payload.map_err(ApiError::from)?;
    validate_sequence_length(request.sequence.len())?;
    validate_ttl(request.ttl_ms)?;
    for step in &request.sequence {
        validate_step(step, state.config.max_duration_ms)?;
    }
    let summary = {
        let mut store = lock(&state.runs)?;
        let now = Instant::now();
        store.prune(now);
        if store.runs.len() >= MAX_RUNS {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "run limit reached; delete a run or wait for expiry",
            ));
        }
        let id = store.new_id();
        let run = Run::new(request.sequence, Some(request.ttl_ms), now);
        let summary = run.summary(&id, now);
        store.runs.insert(id, run);
        summary
    };
    Ok((StatusCode::CREATED, Json(summary)).into_response())
}

async fn inspect(
    State(state): State<AppState>,
    path: Result<Path<String>, PathRejection>,
) -> Result<Json<Summary>, ApiError> {
    let id = path_id(path)?;
    let summary = {
        let mut store = lock(&state.runs)?;
        let now = Instant::now();
        store.prune(now);
        store.get_mut(&id)?.summary(&id, now)
    };
    Ok(Json(summary))
}

async fn receipts(
    State(state): State<AppState>,
    path: Result<Path<String>, PathRejection>,
) -> Result<Json<Value>, ApiError> {
    let id = path_id(path)?;
    let (generation, receipts) = receipt_snapshot(&state, &id)?;
    Ok(Json(
        json!({ "run_id": id, "generation": generation, "receipts": receipts }),
    ))
}

fn receipt_snapshot(state: &AppState, id: &str) -> Result<(u64, VecDeque<Receipt>), ApiError> {
    let mut store = lock(&state.runs)?;
    store.prune(Instant::now());
    let run = store.get_mut(id)?;
    Ok((run.generation, run.receipts.clone()))
}

async fn messages(
    State(state): State<AppState>,
    path: Result<Path<String>, PathRejection>,
) -> Result<Response, ApiError> {
    let id = path_id(path)?;
    let (generation, receipts) = receipt_snapshot(&state, &id)?;
    let messages: Vec<_> = receipts
        .iter()
        .filter_map(|receipt| {
            Some(CapturedMessage {
                attempt: receipt.attempt,
                status: receipt.selected_status_code,
                idempotency_key_first_used_by: receipt.idempotency_key_first_used_by,
                replays_attempt: receipt.replays_attempt,
                message: receipt.message.as_deref()?,
            })
        })
        .collect();
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({ "run_id": id, "generation": generation, "messages": messages })),
    )
        .into_response())
}

async fn reset(
    State(state): State<AppState>,
    path: Result<Path<String>, PathRejection>,
    payload: Result<Json<Object<GenerationRequest>>, JsonRejection>,
) -> Result<Json<Summary>, ApiError> {
    let id = path_id(path)?;
    let Json(Object(request)) = payload.map_err(ApiError::from)?;
    let summary = {
        let mut store = lock(&state.runs)?;
        let now = Instant::now();
        store.prune(now);
        let run = store.get_mut(&id)?;
        run.check_generation(request.generation)?;
        run.generation = run.generation.checked_add(1).ok_or_else(|| {
            ApiError::conflict(
                "generation_space_exhausted",
                "generation space exhausted; create a new run",
            )
        })?;
        run.generation_attempts = 0;
        run.receipts.clear();
        run.keys.clear();
        run.summary(&id, now)
    };
    Ok(Json(summary))
}

async fn delete(
    State(state): State<AppState>,
    path: Result<Path<String>, PathRejection>,
) -> Result<StatusCode, ApiError> {
    let id = path_id(path)?;
    let mut store = lock(&state.runs)?;
    store.prune(Instant::now());
    store.get_mut(&id)?;
    store.runs.remove(&id);
    Ok(StatusCode::NO_CONTENT)
}

struct AttemptGuard {
    store: Arc<Mutex<RunStore>>,
    run_id: String,
    generation: u64,
    attempt: usize,
    started: Instant,
    elapsed_ms: f64,
    finished: bool,
    key: Option<IdempotencyKey>,
    /// The attempt is a new email, not a failure, a refusal or a repeat.
    accepts: bool,
}

impl AttemptGuard {
    fn finish(&mut self, outcome: Outcome) {
        self.complete(outcome, None);
    }

    fn inject(&mut self, stage: &'static str, bytes: usize) {
        self.complete(Outcome::FaultInjected, Some((stage, bytes)));
    }

    fn complete(&mut self, outcome: Outcome, injection: Option<(&'static str, usize)>) {
        if self.finished {
            return;
        }
        self.finished = true;
        self.elapsed_ms = self.started.elapsed().as_secs_f64() * 1000.0;
        // Cancellation cleanup cannot return an API error. A poisoned store is
        // unavailable to future handlers too; do not panic during unwinding.
        let Ok(mut store) = self.store.lock() else {
            return;
        };
        store.prune(Instant::now());
        let Some(run) = store.runs.get_mut(&self.run_id) else {
            return;
        };
        if run.generation != self.generation {
            return;
        }
        if let Some(IdempotencyKey {
            key,
            body: Some(body),
        }) = self.key
            && let Some(used) = run.keys.get_mut(&key)
        {
            used.running -= 1;
            // A client that gave up on a success still sent the email.
            if self.accepts && !matches!(outcome, Outcome::WaitFailed) {
                used.accepted = Some(Accepted {
                    attempt: self.attempt,
                    body,
                    elapsed_ms: self.elapsed_ms,
                });
            }
        }
        // Never insert here: a reset, deletion, expiry, or retention eviction
        // must not be undone by an old request finishing or being dropped.
        if let Some(receipt) = run.receipts.iter_mut().find(|r| r.attempt == self.attempt) {
            if let Some((stage, bytes)) = injection {
                // Publish the simulated acceptance and response loss together
                // before the body returns its intentional transport error.
                receipt.provider_accepted = match receipt.fault {
                    Some(Fault::AcceptThenDrop {}) => Some(receipt.replays_attempt.is_none()),
                    Some(Fault::ConnectionDrop {}) => Some(false),
                    _ => None,
                };
                receipt.injection_stage = Some(stage);
                receipt.injected_body_bytes = Some(bytes);
            }
            receipt.outcome = outcome;
            receipt.elapsed_ms = Some(self.elapsed_ms);
        }
    }
}

impl Drop for AttemptGuard {
    fn drop(&mut self) {
        self.finish(Outcome::HandlerCancelled);
    }
}

pub(crate) type Connection = Option<Extension<ConnectInfo<FaultConnection>>>;

fn message_route<M: DeserializeOwned + Send + 'static>(
    wrap: fn(M) -> Message,
) -> MethodRouter<AppState> {
    post(
        async move |State(state): State<AppState>,
                    path: Result<Path<String>, PathRejection>,
                    version: Version,
                    connection: Connection,
                    headers: HeaderMap,
                    payload: Result<Json<Object<SendRequest<M>>>, JsonRejection>| {
            let id = path_id(path)?;
            let Json(Object(request)) = payload.map_err(ApiError::from)?;
            let message = wrap(request.message.0);
            message.validate()?;
            execute_attempt(
                state,
                id,
                version,
                connection,
                Some(request.generation),
                IdempotencyKey::read(&headers),
                Some(message),
            )
            .await
        },
    )
}

async fn attempt(
    State(state): State<AppState>,
    path: Result<Path<String>, PathRejection>,
    version: Version,
    connection: Connection,
    headers: HeaderMap,
    payload: Result<Json<Object<GenerationRequest>>, JsonRejection>,
) -> Result<Response, ApiError> {
    let id = path_id(path)?;
    let Json(Object(request)) = payload.map_err(ApiError::from)?;
    execute_attempt(
        state,
        id,
        version,
        connection,
        Some(request.generation),
        IdempotencyKey::read(&headers),
        None,
    )
    .await
}

/// Marks an answer that the script did not write, and names its attempt. A
/// provider route can put its provider's answer in place of it.
#[derive(Clone)]
pub(crate) struct OwnAnswer(pub(crate) String);

pub(crate) async fn execute_attempt(
    state: AppState,
    id: String,
    version: Version,
    connection: Connection,
    generation: Option<u64>,
    key: Option<IdempotencyKey>,
    message: Option<Message>,
) -> Result<Response, ApiError> {
    let operation = message.as_ref().map_or("run", Message::channel);
    // Validation and global admission precede sequence consumption. A rejected
    // request consumes no step. This permit is released if reservation fails.
    let permit = state
        .slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| ApiError::capacity_exceeded())?;
    let (step, repeat, mut guard) = {
        let mut store = lock(&state.runs)?;
        let now = Instant::now();
        store.prune(now);
        let run = store.get_mut(&id)?;
        if let Some(generation) = generation {
            run.check_generation(generation)?;
        }
        if run.attempts_started >= MAX_ATTEMPTS_PER_RUN {
            return Err(ApiError::conflict(
                "attempt_budget_exhausted",
                "run attempt budget exhausted; create a new run",
            ));
        }
        let Some(mut step) = run.sequence.get(run.generation_attempts).cloned() else {
            run.list_refused(key, message);
            return Err(ApiError::conflict(
                "sequence_exhausted",
                "sequence exhausted; reset the run before retrying",
            ));
        };
        if step.fault.is_some() && !transport::faults_supported(version, connection.is_some()) {
            return Err(ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "transport faults require HTTP/1.1 through SleepAPI's FaultListener",
            ));
        }
        run.attempts_started += 1;
        run.generation_attempts += 1;
        let attempt = run.generation_attempts;
        let mut first_used_by = None;
        let mut repeat = None;
        if let Some(IdempotencyKey { key, body }) = key {
            let used = run.keys.entry(key).or_insert(KeyUse {
                first_attempt: attempt,
                running: 0,
                accepted: None,
            });
            first_used_by = Some(used.first_attempt);
            if let Some(body) = body {
                // Resend's documented order of checks. A scripted failure skips them.
                if step.is_success() {
                    match used.accepted {
                        _ if used.running > 0 => step.refuse(
                            "concurrent_idempotent_requests",
                            "Another request with this idempotency key is still running.",
                        ),
                        Some(first) if first.body != body => step.refuse(
                            "invalid_idempotent_request",
                            "This idempotency key was already used with a different request body.",
                        ),
                        first => repeat = first,
                    }
                }
                used.running += 1;
            }
        }
        // The first answer: what the first email's step would have returned.
        let repeat = repeat.map(|first| (run.sequence[first.attempt - 1].clone(), first));
        if run.receipts.len() == MAX_RECEIPTS_PER_RUN {
            run.receipts.pop_front();
        }
        run.receipts.push_back(Receipt {
            generation: run.generation,
            attempt,
            sequence_step: attempt,
            selected_status_code: step.status_code,
            method: step.method,
            requested_duration_ms: step.duration_ms,
            outcome: Outcome::Pending,
            elapsed_ms: None,
            fault: step.fault,
            provider_accepted: None,
            injection_stage: None,
            injected_body_bytes: None,
            idempotency_key_first_used_by: first_used_by,
            replays_attempt: repeat.as_ref().map(|(_, first)| first.attempt),
            message: message.map(Arc::new),
        });
        let guard = AttemptGuard {
            store: state.runs.clone(),
            run_id: id.clone(),
            generation: run.generation,
            attempt,
            started: now,
            elapsed_ms: 0.0,
            finished: false,
            key,
            accepts: step.is_success() && repeat.is_none(),
        };
        (step, repeat, guard)
    };
    let permit = match step
        .method
        .wait(Duration::from_millis(step.duration_ms), permit)
        .await
    {
        Ok(permit) => permit,
        Err(error) => {
            guard.finish(Outcome::WaitFailed);
            tracing::error!(%error, "waiting task failed");
            return Err(ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "waiting task failed",
            ));
        }
    };
    let status = validate_simulated_status(step.status_code)?;
    if let Some(fault) = step.fault {
        let mut response = step.fixture.as_ref().map_or_else(
            || (status, "").into_response(),
            |fixture| fixture.response(status),
        );
        // The callback owns the guard and the original admission permit. If
        // Hyper drops the body before injection, guard Drop records cancellation
        // and capacity is released without claiming a fault was delivered.
        *response.body_mut() = match fault {
            Fault::ConnectionDrop {} | Fault::AcceptThenDrop {} => {
                transport::connection_drop(move || {
                    guard.inject("before_headers", 0);
                    drop(permit);
                })
            }
            Fault::TruncatedResponse { after_bytes } => {
                let bytes = step.fixture.as_ref().expect("validated fixture").bytes();
                response
                    .headers_mut()
                    .insert(header::CONTENT_LENGTH, HeaderValue::from(bytes.len()));
                let Extension(ConnectInfo(connection)) = connection.expect("validated transport");
                transport::truncated_response(
                    &connection,
                    bytes.slice(..after_bytes),
                    bytes.len() as u64,
                    move || {
                        guard.inject("after_body_prefix", after_bytes);
                        drop(permit);
                    },
                )
            }
        };
        return Ok(response);
    }
    drop(permit);
    guard.finish(Outcome::Completed);
    let (step, attempt, elapsed_ms) = match repeat {
        Some((step, first)) => (step, first.attempt, first.elapsed_ms),
        None => (step, guard.attempt, guard.elapsed_ms),
    };
    // Status was validated before storing the sequence.
    let status = validate_simulated_status(step.status_code)?;
    if let Some(fixture) = &step.fixture {
        return Ok(fixture.response(status));
    }
    let mut result = json!({
        "operation": operation, "simulated": true, "run_id": id,
        "generation": guard.generation, "attempt": attempt, "sequence_step": attempt,
        "method": step.method, "requested_duration_ms": step.duration_ms,
        "elapsed_ms": elapsed_ms, "status_code": step.status_code,
        "blocks_thread": step.method.blocks_thread(),
    });
    if status.is_client_error() || status.is_server_error() {
        result["error"] = json!(ErrorDetails::simulated(status));
    }
    let mut response = with_simulation_headers((status, Json(result)).into_response());
    let name = format!("{id}-{}-{attempt}", guard.generation);
    response.extensions_mut().insert(OwnAnswer(name));
    Ok(response)
}
