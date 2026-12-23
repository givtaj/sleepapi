use std::process::Command;

const EXPECTED: &str = "\
SleepAPI demo: a lost reply, recovered

1. Started a temporary SleepAPI server at http://127.0.0.1:PORT.
2. Told it to accept the next email with 202, then drop the connection
   before replying (POST /runs).
3. Sent a welcome email to ada@example.test, as your worker would
   (POST /runs/{run_id}/email).
   No reply came: the connection closed before any response bytes.
   Resending now would deliver the email twice if the provider has it.
4. Read the attempt's receipt instead (GET /runs/{run_id}/receipts):
   outcome fault_injected, provider_accepted true.
5. The provider accepted the email, so your worker can mark it sent instead of
   resending. SleepAPI captured 1 email (GET /runs/{run_id}/messages).
6. Stopped the temporary server.

PASS: the reply was lost, the receipt showed the email was accepted, and it was sent once.
";

#[test]
fn demo_shows_a_lost_reply_and_its_recovery() {
    let output = Command::new(env!("CARGO_BIN_EXE_sleepapi"))
        .arg("demo")
        // The demo owns its server, so the server's settings must not matter.
        .env("SLEEPAPI_ADDR", "127.0.0.1:1")
        .env("SLEEPAPI_RUNS_FILE", "/nonexistent/sleepapi-runs.json")
        .output()
        .unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");
    assert_eq!(stderr, "");

    // The server listens on a free port, so replace its number before comparing.
    let stdout = String::from_utf8(output.stdout).unwrap();
    let (before, after) = stdout
        .split_once("http://127.0.0.1:")
        .expect("the demo should print its server's address");
    let port: String = after.chars().take_while(char::is_ascii_digit).collect();
    assert!(port.parse::<u16>().is_ok_and(|port| port != 0), "{stdout}");
    let stdout = format!("{before}http://127.0.0.1:PORT{}", &after[port.len()..]);
    assert_eq!(stdout, EXPECTED);
}
