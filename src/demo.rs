//! `sleepapi demo`: show a lost reply and its recovery on a temporary server.
//!
//! The demo plays the worker: the provider accepts its email but drops the
//! connection before replying (`accept_then_drop`), and the demo reads the
//! attempt's receipt instead of resending. `scripts/verify-lost-reply.py` checks
//! a recovery from the same fault, but its worker posts to
//! `/runs/{run_id}/attempts` and restarts before it reads the receipt.

use std::{
    future::IntoFuture,
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    time::Duration,
};

use serde_json::{Value, json};
use sleepapi::{
    Config, router,
    transport::{FaultConnection, FaultListener},
};
use tokio::{net::TcpListener, runtime::Builder};

const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_REPLY_BYTES: u64 = 64 * 1024;
const RECIPIENT: &str = "ada@example.test";

pub fn run(out: &mut impl Write) -> io::Result<()> {
    // The server runs on the runtime's thread while this thread plays the worker.
    let runtime = Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()?;
    let listener = runtime.block_on(TcpListener::bind((Ipv4Addr::LOCALHOST, 0)))?;
    let address = listener.local_addr()?;
    let app = router(Config::default())?;
    runtime.spawn(
        axum::serve(
            FaultListener::new(listener),
            app.into_make_service_with_connect_info::<FaultConnection>(),
        )
        .into_future(),
    );
    writeln!(out, "SleepAPI demo: a lost reply, recovered\n")?;
    writeln!(
        out,
        "1. Started a temporary SleepAPI server at http://{address}."
    )?;
    let result = lose_and_recover(address, out);
    // Dropping the runtime stops the server and closes its port.
    drop(runtime);
    result?;
    writeln!(out, "6. Stopped the temporary server.\n")?;
    writeln!(
        out,
        "PASS: the reply was lost, the receipt showed the email was accepted, and it was sent once."
    )
}

fn lose_and_recover(address: SocketAddr, out: &mut impl Write) -> io::Result<()> {
    let run = call(
        address,
        "POST",
        "/runs",
        Some(&json!({"sequence": [
            {"status_code": 202, "duration_ms": 0, "fault": {"type": "accept_then_drop"}}
        ]})),
        201,
    )?;
    let (Some(run_id), Some(generation)) = (run["run_id"].as_str(), run["generation"].as_u64())
    else {
        return Err(io::Error::other(format!("POST /runs returned {run}")));
    };
    let path = format!("/runs/{run_id}");
    writeln!(
        out,
        "2. Told it to accept the next email with 202, then drop the connection\n   \
         before replying (POST /runs)."
    )?;

    let email = json!({"generation": generation, "message": {
        "to": RECIPIENT, "subject": "Welcome", "text": "Hello Ada"
    }});
    let reply = exchange(address, "POST", &format!("{path}/email"), Some(&email))?;
    if !reply.is_empty() {
        return Err(io::Error::other(format!(
            "the email's reply was not lost: {}",
            status_line(&reply)
        )));
    }
    writeln!(
        out,
        "3. Sent a welcome email to {RECIPIENT}, as your worker would\n   \
         (POST /runs/{{run_id}}/email).\n   \
         No reply came: the connection closed before any response bytes.\n   \
         Resending now would deliver the email twice if the provider has it."
    )?;

    let receipts = call(address, "GET", &format!("{path}/receipts"), None, 200)?;
    let receipt = match receipts["receipts"].as_array().map(Vec::as_slice) {
        Some([receipt]) if receipt["generation"] == generation && receipt["attempt"] == 1 => {
            receipt
        }
        _ => {
            return Err(io::Error::other(format!(
                "expected one receipt, got {receipts}"
            )));
        }
    };
    if receipt["selected_status_code"] != 202
        || receipt["outcome"] != "fault_injected"
        || receipt["provider_accepted"] != true
    {
        return Err(io::Error::other(format!(
            "the receipt does not show an accepted email: {receipt}"
        )));
    }
    writeln!(
        out,
        "4. Read the attempt's receipt instead (GET /runs/{{run_id}}/receipts):\n   \
         outcome {}, provider_accepted {}.",
        receipt["outcome"].as_str().unwrap_or_default(),
        receipt["provider_accepted"]
    )?;

    let messages = call(address, "GET", &format!("{path}/messages"), None, 200)?;
    match messages["messages"].as_array().map(Vec::as_slice) {
        Some([message]) if message["message"]["to"] == RECIPIENT => {}
        _ => {
            return Err(io::Error::other(format!(
                "expected one email, got {messages}"
            )));
        }
    }
    writeln!(
        out,
        "5. The provider accepted the email, so your worker can mark it sent instead of\n   \
         resending. SleepAPI captured 1 email (GET /runs/{{run_id}}/messages)."
    )?;
    Ok(())
}

/// Send a request and return its JSON body, which must come with `status`.
fn call(
    address: SocketAddr,
    method: &str,
    path: &str,
    body: Option<&Value>,
    status: u16,
) -> io::Result<Value> {
    let reply = exchange(address, method, path, body)?;
    let line = status_line(&reply);
    let start = reply.windows(4).position(|bytes| bytes == b"\r\n\r\n");
    match start {
        Some(start) if line.starts_with(&format!("HTTP/1.1 {status} ")) => {
            Ok(serde_json::from_slice(&reply[start + 4..])?)
        }
        _ => Err(io::Error::other(format!(
            "{method} {path} answered {line:?}, expected {status}"
        ))),
    }
}

/// Send one HTTP/1.1 request on a new connection and read until the server
/// closes it. A reset ends the reply as a close does, so a lost reply comes
/// back empty.
fn exchange(
    address: SocketAddr,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> io::Result<Vec<u8>> {
    let mut stream = TcpStream::connect_timeout(&address, TIMEOUT)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let mut request =
        format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n");
    let body = body.map(Value::to_string).unwrap_or_default();
    if !body.is_empty() {
        request += &format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        );
    }
    stream.write_all(format!("{request}\r\n{body}").as_bytes())?;
    let mut reply = Vec::new();
    match stream.take(MAX_REPLY_BYTES).read_to_end(&mut reply) {
        Err(error) if error.kind() != io::ErrorKind::ConnectionReset => Err(error),
        _ => Ok(reply),
    }
}

fn status_line(reply: &[u8]) -> String {
    let line = reply
        .split(|byte| *byte == b'\r')
        .next()
        .unwrap_or_default();
    String::from_utf8_lossy(line).into_owned()
}

#[cfg(test)]
mod tests {
    use std::{
        net::{Shutdown, TcpListener},
        thread,
    };

    use super::*;

    /// Play the worker against a stub that gives these replies, one per
    /// connection, whatever the request says.
    fn run_against_stub(
        email_reply: &str,
        provider_accepted: bool,
        captured: usize,
    ) -> io::Result<()> {
        let messages = vec![json!({"message": {"to": RECIPIENT}}); captured];
        let receipt = json!({
            "generation": 1, "attempt": 1, "selected_status_code": 202,
            "outcome": "fault_injected", "provider_accepted": provider_accepted
        });
        let replies = [
            format!(
                "HTTP/1.1 201 Created\r\n\r\n{}",
                json!({"run_id": "run-1", "generation": 1})
            ),
            email_reply.to_owned(),
            format!("HTTP/1.1 200 OK\r\n\r\n{}", json!({"receipts": [receipt]})),
            format!("HTTP/1.1 200 OK\r\n\r\n{}", json!({"messages": messages})),
        ];
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let address = listener.local_addr()?;
        thread::spawn(move || {
            for reply in replies {
                let (mut stream, _) = listener.accept().unwrap();
                stream.write_all(reply.as_bytes()).unwrap();
                stream.shutdown(Shutdown::Write).unwrap();
                // Closing with the request unread would reset the connection.
                io::copy(&mut stream, &mut io::sink()).unwrap();
            }
        });
        lose_and_recover(address, &mut io::sink())
    }

    #[test]
    fn a_step_that_goes_wrong_fails_the_demo() {
        run_against_stub("", true, 1).unwrap();
        // The email's reply arrives, the provider did not accept the email, or
        // the email was sent twice.
        assert!(run_against_stub("HTTP/1.1 202 Accepted\r\n\r\n", true, 1).is_err());
        assert!(run_against_stub("", false, 1).is_err());
        assert!(run_against_stub("", true, 2).is_err());
    }
}
