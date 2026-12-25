//! A retry with the same `Idempotency-Key`, sent over a real connection.
use std::{io, net::SocketAddr, time::Duration};

use serde_json::{Value, json};
use sleepapi::{
    Config, router,
    transport::{FaultConnection, FaultListener},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinHandle,
    time::timeout,
};

const KEY: &str = "order-12/receipt";

struct Server {
    address: SocketAddr,
    task: JoinHandle<io::Result<()>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Server {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let app = router(Config::default()).unwrap();
        let task = tokio::spawn(async move {
            axum::serve(
                FaultListener::new(listener),
                app.into_make_service_with_connect_info::<FaultConnection>(),
            )
            .await
        });
        Self { address, task }
    }

    /// The status and body, or `None` when the connection ends without an answer.
    async fn request(
        &self,
        method: &str,
        path: &str,
        key: Option<&str>,
        body: &str,
    ) -> Option<(u16, String)> {
        let key = key.map_or_else(String::new, |key| format!("Idempotency-Key: {key}\r\n"));
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n{key}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let response = timeout(Duration::from_secs(5), async {
            let mut stream = TcpStream::connect(self.address).await.unwrap();
            stream.write_all(request.as_bytes()).await.unwrap();
            let mut response = Vec::new();
            match stream.read_to_end(&mut response).await {
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::ConnectionReset => {}
                Err(error) => panic!("read failed: {error}"),
            }
            String::from_utf8(response).unwrap()
        })
        .await
        .expect("HTTP exchange did not terminate");
        let (head, body) = response.split_once("\r\n\r\n")?;
        let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
        Some((status, body.into()))
    }

    async fn create(&self, sequence: Value) -> String {
        let body = json!({ "sequence": sequence }).to_string();
        let (status, run) = self.request("POST", "/runs", None, &body).await.unwrap();
        assert_eq!(status, 201, "{run}");
        let run: Value = serde_json::from_str(&run).unwrap();
        format!("/runs/{}", run["run_id"].as_str().unwrap())
    }

    /// One send through the Resend route.
    async fn send(&self, run: &str, key: Option<&str>, email: &Value) -> Option<(u16, Value)> {
        let path = format!("{run}/providers/latest/resend/emails");
        let (status, body) = self.request("POST", &path, key, &email.to_string()).await?;
        Some((status, serde_json::from_str(&body).unwrap()))
    }

    /// The `messages` or the `receipts` of a run.
    async fn list(&self, run: &str, name: &str) -> Vec<Value> {
        let (status, body) = self
            .request("GET", &format!("{run}/{name}"), None, "")
            .await
            .unwrap();
        assert_eq!(status, 200, "{body}");
        let mut snapshot: Value = serde_json::from_str(&body).unwrap();
        serde_json::from_value(snapshot[name].take()).unwrap()
    }
}

fn email() -> Value {
    json!({"from":"sender@example.test","to":"reader@example.test","subject":"Receipt","text":"Order #12"})
}

/// A success that answers with `id`.
fn accept(id: &str) -> Value {
    json!({"status_code":200,"duration_ms":0,"fixture":{"body":json!({ "id": id }).to_string()}})
}

/// A success that answers with `id`, and whose reply is lost.
fn lose(id: &str) -> Value {
    let mut step = accept(id);
    step["fault"] = json!({"type":"accept_then_drop"});
    step
}

#[tokio::test]
async fn without_a_key_the_retry_is_a_second_email() {
    let server = Server::start().await;
    let run = server
        .create(json!([lose("email-1"), accept("email-2")]))
        .await;
    assert_eq!(server.send(&run, None, &email()).await, None);
    assert_eq!(
        server.send(&run, None, &email()).await,
        Some((200, json!({"id":"email-2"})))
    );
    let messages = server.list(&run, "messages").await;
    assert_eq!(messages.len(), 2);
    for entry in messages.iter().chain(&server.list(&run, "receipts").await) {
        assert!(
            entry.get("idempotency_key_first_used_by").is_none(),
            "{entry}"
        );
        assert!(entry.get("replays_attempt").is_none(), "{entry}");
    }
}

#[tokio::test]
async fn with_the_same_key_the_retry_gets_the_first_answer() {
    let server = Server::start().await;
    let run = server
        .create(json!([lose("email-1"), accept("email-2")]))
        .await;
    assert_eq!(server.send(&run, Some(KEY), &email()).await, None);
    assert_eq!(
        server.send(&run, Some(KEY), &email()).await,
        Some((200, json!({"id":"email-1"})))
    );
    for name in ["messages", "receipts"] {
        let entries = server.list(&run, name).await;
        assert_eq!(entries.len(), 2);
        for entry in &entries {
            assert_eq!(entry["idempotency_key_first_used_by"], 1, "{entry}");
        }
        assert!(entries[0].get("replays_attempt").is_none());
        assert_eq!(entries[1]["replays_attempt"], 1);
    }
}
