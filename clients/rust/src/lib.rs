//! Send email and SMS to a local SleepAPI HTTP server. The caller owns retry policy.
//! Use [`embedded::MessageRun`] to simulate sends entirely inside a Rust process.

use reqwest::{Client, Method, Response, StatusCode, Url};
use serde::{Deserialize, Serialize};
pub use sleepapi_sim as embedded;
pub use sleepapi_sim::{Attempt, Email, Message as CapturedMessage, Sms, Step};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("expected an absolute HTTP base URL without credentials, query, or fragment")]
    InvalidBaseUrl,
    #[error(transparent)]
    Http(#[from] reqwest::Error),
    #[error("SleepAPI returned unexpected status {0} for a run management request")]
    ManagementStatus(StatusCode),
    #[error("SleepAPI returned invalid or mismatched run coordinates")]
    InvalidRun,
    #[error("the run changed generation (expected {expected}, found {actual})")]
    StaleGeneration { expected: u64, actual: u64 },
}

#[derive(Clone, Debug)]
pub struct SleepApi {
    client: Client,
    base: Url,
}

impl SleepApi {
    /// Connect lazily. URL path prefixes (for reverse proxies) are preserved.
    pub fn connect(base_url: &str) -> Result<Self, Error> {
        let base = Url::parse(base_url).map_err(|_| Error::InvalidBaseUrl)?;
        if base.scheme() != "http"
            || base.host().is_none()
            || !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
        {
            return Err(Error::InvalidBaseUrl);
        }
        let client = Client::builder()
            .http1_only()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .build()?;
        Ok(Self { client, base })
    }

    fn url(&self, segments: &[&str]) -> Url {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .expect("validated hierarchical HTTP URL")
            .pop_if_empty()
            .extend(segments.iter().copied());
        url
    }

    /// Creates a finite response sequence. Use separate runs for independent senders.
    pub async fn create_run(&self, sequence: &[Step]) -> Result<Run, Error> {
        #[derive(Serialize)]
        struct Create<'a> {
            sequence: &'a [Step],
        }
        let response = self
            .client
            .post(self.url(&["runs"]))
            .json(&Create { sequence })
            .send()
            .await?;
        let handle = expect(response, StatusCode::CREATED)?.json().await?;
        Ok(Run {
            sender: self.attach_run(handle)?,
        })
    }

    /// Attaches a sender to an existing run without contacting the server.
    /// Each submission carries the supplied generation. The creating process owns cleanup.
    pub fn attach_run(&self, handle: RunHandle) -> Result<AttachedRun, Error> {
        // The URL parser strips tabs and line breaks even inside a single path segment.
        if matches!(handle.run_id.as_str(), "" | "." | "..")
            || handle.run_id.contains(['\t', '\r', '\n'])
            || handle.generation == 0
        {
            return Err(Error::InvalidRun);
        }
        Ok(AttachedRun {
            api: self.clone(),
            handle,
        })
    }
}

fn expect(response: Response, expected: StatusCode) -> Result<Response, Error> {
    if response.status() == expected {
        Ok(response)
    } else {
        Err(Error::ManagementStatus(response.status()))
    }
}

/// Run coordinates that can be serialized and passed to another process.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct RunHandle {
    pub run_id: String,
    pub generation: u64,
}

/// A sender for one run and generation.
#[derive(Debug)]
pub struct AttachedRun {
    api: SleepApi,
    handle: RunHandle,
}

#[derive(Debug)]
pub struct Run {
    sender: AttachedRun,
}

#[derive(Debug, Deserialize)]
pub struct Receipt {
    pub attempt: usize,
    pub selected_status_code: u16,
    pub outcome: String,
    pub provider_accepted: Option<bool>,
}

impl AttachedRun {
    fn request(&self, method: Method, operation: &str) -> reqwest::RequestBuilder {
        self.api.client.request(
            method,
            self.api.url(&["runs", &self.handle.run_id, operation]),
        )
    }

    async fn send(&self, channel: &str, message: &impl Serialize) -> Result<Response, Error> {
        #[derive(Serialize)]
        struct Send<'a, T> {
            generation: u64,
            message: &'a T,
        }
        Ok(self
            .request(Method::POST, channel)
            .json(&Send {
                generation: self.handle.generation,
                message,
            })
            .send()
            .await?)
    }

    /// Performs one submission. Inspect status and headers before reading the body.
    pub async fn send_email(&self, email: &Email) -> Result<Response, Error> {
        self.send("email", email).await
    }

    /// Performs one submission. Connection loss and incomplete bodies surface in reqwest.
    pub async fn send_sms(&self, sms: &Sms) -> Result<Response, Error> {
        self.send("sms", sms).await
    }
}

impl Run {
    /// Returns coordinates to give to a worker using the same SleepAPI service.
    pub fn handle(&self) -> RunHandle {
        self.sender.handle.clone()
    }

    pub fn id(&self) -> &str {
        &self.sender.handle.run_id
    }

    pub fn generation(&self) -> u64 {
        self.sender.handle.generation
    }

    /// Borrows a send-only view for a worker running in this process.
    pub fn sender(&self) -> &AttachedRun {
        &self.sender
    }

    pub async fn send_email(&self, email: &Email) -> Result<Response, Error> {
        self.sender.send_email(email).await
    }

    pub async fn send_sms(&self, sms: &Sms) -> Result<Response, Error> {
        self.sender.send_sms(sms).await
    }

    pub async fn attempts(&self) -> Result<Vec<Attempt>, Error> {
        #[derive(Deserialize)]
        struct Snapshot {
            #[serde(flatten)]
            handle: RunHandle,
            messages: Vec<Attempt>,
        }
        let response = self.sender.request(Method::GET, "messages").send().await?;
        let snapshot: Snapshot = expect(response, StatusCode::OK)?.json().await?;
        self.check_snapshot(snapshot.handle)?;
        Ok(snapshot.messages)
    }

    pub async fn receipts(&self) -> Result<Vec<Receipt>, Error> {
        #[derive(Deserialize)]
        struct Snapshot {
            #[serde(flatten)]
            handle: RunHandle,
            receipts: Vec<Receipt>,
        }
        let response = self.sender.request(Method::GET, "receipts").send().await?;
        let snapshot: Snapshot = expect(response, StatusCode::OK)?.json().await?;
        self.check_snapshot(snapshot.handle)?;
        Ok(snapshot.receipts)
    }

    fn check_snapshot(&self, handle: RunHandle) -> Result<(), Error> {
        if handle.run_id != self.id() {
            return Err(Error::InvalidRun);
        }
        let actual = handle.generation;
        let expected = self.generation();
        if expected != actual {
            return Err(Error::StaleGeneration { expected, actual });
        }
        Ok(())
    }

    /// Deletes the entire run. The controller that created it owns cleanup.
    pub async fn delete(&self) -> Result<(), Error> {
        let api = &self.sender.api;
        let response = api
            .client
            .delete(api.url(&["runs", self.id()]))
            .send()
            .await?;
        if response.status() != StatusCode::NOT_FOUND {
            expect(response, StatusCode::NO_CONTENT)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_urls_preserve_base_paths_and_snapshot_identity() {
        let api = SleepApi::connect("http://localhost:3000/simulation/").unwrap();
        assert_eq!(
            api.url(&["runs", "test/1", "sms"]).path(),
            "/simulation/runs/test%2F1/sms"
        );
        let coordinates = serde_json::json!({"run_id":"test/1","generation":1});
        let run = Run {
            sender: api
                .attach_run(serde_json::from_value(coordinates.clone()).unwrap())
                .unwrap(),
        };
        assert_eq!(serde_json::to_value(run.handle()).unwrap(), coordinates);
        assert!(matches!(
            run.check_snapshot(RunHandle {
                run_id: "other".into(),
                generation: 1
            }),
            Err(Error::InvalidRun)
        ));
        assert!(matches!(
            run.check_snapshot(RunHandle {
                run_id: "test/1".into(),
                generation: 2
            }),
            Err(Error::StaleGeneration { .. })
        ));
    }

    #[test]
    fn attaching_rejects_invalid_coordinates_locally() {
        let api = SleepApi::connect("http://127.0.0.1:1").unwrap();
        for (id, generation) in [
            ("", 1),
            (".", 1),
            ("..", 1),
            ("run\t1", 1),
            ("\r..", 1),
            (".\n.", 1),
            ("run-1", 0),
        ] {
            let handle = RunHandle {
                run_id: id.into(),
                generation,
            };
            assert!(matches!(api.attach_run(handle), Err(Error::InvalidRun)));
        }
    }
}
