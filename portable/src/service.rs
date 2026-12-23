//! Portable HTTP subset shared by the browser/Node fetch adapter and WASI HTTP.
//! Admitting an attempt and selecting its reply are synchronous. Each host
//! performs the wait and finalizes the bounded receipt afterwards.
use super::*;
use crate::wire::Object;
use serde::de::DeserializeOwned;
use std::collections::HashMap;

struct Stored {
    run: MessageRun,
    expires_ms: f64,
}

#[derive(Default)]
pub(crate) struct Service {
    runs: HashMap<String, Stored>,
}

// Web Crypto, in a browser or Node.js. std has no random source on this target.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
use crate::web::random_u64;

// WASI's random interface.
#[cfg(all(target_os = "wasi", target_env = "p2"))]
use wasip2::random::random::get_random_u64 as random_u64;

/// In native tests, std's `RandomState`, which gives different numbers in each
/// process. It is not a secure random source.
#[cfg(not(any(
    all(target_arch = "wasm32", target_os = "unknown"),
    all(target_os = "wasi", target_env = "p2")
)))]
fn random_u64() -> u64 {
    use std::hash::{BuildHasher, Hasher, RandomState};
    RandomState::new().build_hasher().finish()
}

#[derive(Serialize)]
pub(crate) struct Action {
    pub reply: Option<Reply>,
    pub delay_ms: u64,
    pub token: Option<Token>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Token {
    run_id: String,
    attempt: usize,
    started_ms: f64,
}

impl From<Reply> for Action {
    fn from(reply: Reply) -> Self {
        Self {
            reply: Some(reply),
            delay_ms: 0,
            token: None,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    sequence: Vec<Object<Step>>,
    #[serde(default = "ttl_default")]
    ttl_ms: u64,
}
fn ttl_default() -> u64 {
    300_000
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope<M> {
    generation: u64,
    message: Object<M>,
}

fn error(status: u16, message: impl fmt::Display) -> Reply {
    Reply::json(
        status,
        json!({"simulated": false,"error": {"message":message.to_string()}}),
    )
}

fn decode<T: DeserializeOwned>(body: &[u8]) -> Result<T, Reply> {
    // Validate syntax even when an early field or array shape is invalid.
    serde_json::from_slice::<serde::de::IgnoredAny>(body).map_err(|e| error(400, e))?;
    serde_json::from_slice::<Object<T>>(body)
        .map(|object| object.0)
        .map_err(|e| error(422, e))
}

impl Service {
    pub fn request(
        &mut self,
        method: &str,
        path: &str,
        body: &[u8],
        now_ms: f64,
        allow_logical_fault: bool,
        content_type: &str,
    ) -> Action {
        self.runs.retain(|_, stored| stored.expires_ms > now_ms);
        if method == "POST"
            && !content_type.parse::<mime::Mime>().is_ok_and(|media| {
                media.type_() == mime::APPLICATION
                    && (media.subtype() == mime::JSON || media.suffix() == Some(mime::JSON))
            })
        {
            return error(415, "expected a JSON Content-Type").into();
        }
        if body.len() > 8192 {
            return error(413, "request exceeds 8 KiB").into();
        }
        match self.route(method, path, body, now_ms, allow_logical_fault) {
            Ok(action) => action,
            Err(response) => response.into(),
        }
    }

    fn route(
        &mut self,
        method: &str,
        path: &str,
        body: &[u8],
        now_ms: f64,
        allow_logical_fault: bool,
    ) -> Result<Action, Reply> {
        if path == "/health" && method == "GET" {
            return Ok(Reply::json(200, json!({"status":"ok"})).into());
        }
        if path == "/runs" && method == "POST" {
            let config: Create = decode(body)?;
            if !(1..=3_600_000).contains(&config.ttl_ms) {
                return Err(error(422, "ttl_ms must be 1..=3600000"));
            }
            if !allow_logical_fault && config.sequence.iter().any(|s| s.0.fault.is_some()) {
                return Err(error(
                    422,
                    "WASI HTTP supports complete responses; socket faults require the native server",
                ));
            }
            let run = MessageRun::new(config.sequence.into_iter().map(|s| s.0).collect())
                .map_err(|e| error(422, e))?;
            if self.runs.len() >= 64 {
                return Err(error(429, "live run limit reached"));
            }
            let id = self.new_id(random_u64)?;
            self.runs.insert(
                id.clone(),
                Stored {
                    run,
                    expires_ms: now_ms + config.ttl_ms as f64,
                },
            );
            return Ok(Reply::json(201, json!({"run_id":id,"generation":1})).into());
        }
        let mut segments = path
            .strip_prefix("/runs/")
            .ok_or_else(|| error(404, "unknown route"))?
            .split('/');
        let id = segments.next().unwrap_or("");
        let route = segments.next();
        if segments.next().is_some() {
            return Err(error(404, "unknown messaging route"));
        }
        let stored = self
            .runs
            .get_mut(id)
            .ok_or_else(|| error(404, "run expired or missing"))?;
        match (method, route) {
            ("DELETE", None) => {
                self.runs.remove(id);
                Ok(Reply {
                    status: 204,
                    headers: BTreeMap::new(),
                    body: String::new(),
                }
                .into())
            }
            ("GET", Some("messages")) => Ok(Reply::json(
                200,
                json!({"run_id":id,"generation":1,"messages":stored.run.attempts()}),
            )
            .into()),
            ("GET", Some("receipts")) => Ok(Reply::json(
                200,
                json!({"run_id":id,"generation":1,"receipts":stored.run.receipts()}),
            )
            .into()),
            ("POST", Some(channel @ ("email" | "sms"))) => {
                let (generation, message) = if channel == "email" {
                    let envelope: Envelope<Email> = decode(body)?;
                    (envelope.generation, Message::Email(envelope.message.0))
                } else {
                    let envelope: Envelope<Sms> = decode(body)?;
                    (envelope.generation, Message::Sms(envelope.message.0))
                };
                if generation != 1 {
                    return Err(error(409, "stale generation"));
                }
                let attempt = stored.run.reserve(message).map_err(|e| error(409, e))?;
                let step = &stored.run.sequence[attempt - 1];
                Ok(Action {
                    reply: step.fault.is_none().then(|| step.reply()),
                    delay_ms: step.duration_ms,
                    token: Some(Token {
                        run_id: id.to_string(),
                        attempt,
                        started_ms: now_ms,
                    }),
                })
            }
            _ => Err(error(404, "unknown messaging route")),
        }
    }

    /// `run-` and 12 random digits that no stored run has. Gives up after 16
    /// tries, so a random source that repeats itself cannot hang a request.
    fn new_id(&self, mut random: impl FnMut() -> u64) -> Result<String, Reply> {
        for _ in 0..16 {
            let id = format!("run-{}", 100_000_000_000 + random() % 900_000_000_000);
            if !self.runs.contains_key(&id) {
                return Ok(id);
            }
        }
        Err(error(503, "could not choose a new run ID"))
    }

    pub fn finish(&mut self, token: Token, now_ms: f64, cancelled: bool) {
        if let Some(stored) = self.runs.get_mut(&token.run_id)
            && stored.expires_ms > now_ms
        {
            stored.run.finish(
                token.attempt,
                (now_ms - token.started_ms).max(0.0),
                cancelled,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `run_id` from the reply to `POST /runs`.
    fn created_id(create: Action) -> String {
        let reply = create.reply.unwrap();
        assert_eq!(reply.status, 201);
        let body: Value = serde_json::from_str(&reply.body).unwrap();
        body["run_id"].as_str().unwrap().to_owned()
    }

    #[test]
    fn rejects_invalid_media_syntax_and_nested_shapes_before_admission() {
        let mut service = Service::default();
        for (body, media, status) in [
            (r#"{"sequence":[{"status_code":202}]}"#, "text/plain", 415),
            (r#"{"sequence":["#, "application/json", 400),
            (
                r#"{"sequence":[{"status_code":202,"fixture":["data"]}]}"#,
                "application/json",
                422,
            ),
            (
                r#"{"sequence":[{"status_code":202,"fault":{"type":"accept_then_drop","oops":5}}]}"#,
                "application/json",
                422,
            ),
            (
                r#"{"sequence":[{"status_code":202,"fixture":{"body":"ok","headers":{"retry-after":"1","retry-after":"2"}}}]}"#,
                "application/json",
                422,
            ),
        ] {
            let action = service.request("POST", "/runs", body.as_bytes(), 0.0, true, media);
            assert_eq!(action.reply.unwrap().status, status, "{body}");
        }
        let id = created_id(service.request(
            "POST",
            "/runs",
            br#"{"sequence":[{"status_code":202,"duration_ms":0}]}"#,
            0.0,
            true,
            "application/json",
        ));
        let path = &format!("/runs/{id}/email");
        for body in [
            r#"{"generation":1,"message":["to","subject","text"]}"#,
            r#"{"generation":1,"message":{"to":"a","to":"b","subject":"s","text":"t"}}"#,
        ] {
            assert_eq!(
                service
                    .request("POST", path, body.as_bytes(), 0.0, true, "application/json")
                    .reply
                    .unwrap()
                    .status,
                422
            );
        }
        let valid = br#"{"generation":1,"message":{"to":"a","subject":"s","text":"t"}}"#;
        assert_eq!(
            service
                .request("POST", path, valid, 0.0, true, "application/json")
                .reply
                .unwrap()
                .status,
            202
        );
    }

    #[test]
    fn a_run_id_from_another_instance_is_not_found() {
        let create = |service: &mut Service| {
            created_id(service.request(
                "POST",
                "/runs",
                br#"{"sequence":[{"status_code":202}]}"#,
                0.0,
                true,
                "application/json",
            ))
        };
        let mut before = Service::default();
        let old_id = create(&mut before);
        let mut after = Service::default();
        let new_id = create(&mut after);
        for id in [&old_id, &new_id] {
            let number = id.strip_prefix("run-").unwrap();
            assert!(number.bytes().all(|byte| byte.is_ascii_digit()), "{id}");
        }
        assert_ne!(old_id, new_id);
        let path = format!("/runs/{old_id}/messages");
        let reply = after.request("GET", &path, &[], 0.0, true, "").reply;
        assert_eq!(reply.unwrap().status, 404);
    }

    #[test]
    fn a_random_source_that_repeats_itself_gets_503() {
        let mut service = Service::default();
        let id = service.new_id(|| 7).unwrap();
        let run = MessageRun::new(vec![Step::response(202)]).unwrap();
        service.runs.insert(
            id,
            Stored {
                run,
                expires_ms: 1.0,
            },
        );
        let reply = service.new_id(|| 7).unwrap_err();
        assert_eq!(reply.status, 503);
        assert!(reply.body.contains("could not choose a new run ID"));
    }

    #[test]
    fn old_delayed_send_cannot_recreate_expired_or_deleted_run() {
        let mut service = Service::default();
        for (i, delete) in [false, true].into_iter().enumerate() {
            let now = 100.0 * i as f64;
            let id = created_id(service.request(
                "POST",
                "/runs",
                br#"{"sequence":[{"status_code":202}],"ttl_ms":10}"#,
                now,
                true,
                "application/json",
            ));
            let path = format!("/runs/{id}");
            let action = service.request(
                "POST",
                &format!("{path}/sms"),
                br#"{"generation":1,"message":{"to":"test","text":"hi"}}"#,
                now,
                true,
                "application/json",
            );
            if delete {
                service.request("DELETE", &path, &[], now, true, "");
            }
            service.finish(action.token.unwrap(), now + 20.0, false);
            assert_eq!(
                service
                    .request(
                        "GET",
                        &format!("{path}/receipts"),
                        &[],
                        now + 20.0,
                        true,
                        ""
                    )
                    .reply
                    .unwrap()
                    .status,
                404
            );
        }
    }
}
