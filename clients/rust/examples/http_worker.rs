//! Run against native/Docker, or pass --responses-only for WASI HTTP.
use std::{error::Error, time::Duration};

use serde_json::json;
use sleepapi_client::{AttachedRun, CapturedMessage, Email, Run, SleepApi, Sms, Step};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn welcome_email() -> Email {
    Email {
        to: "ada@example.test".into(),
        subject: "Welcome, Ada!".into(),
        text: "Hello Ada, your account is ready.".into(),
    }
}

async fn welcome(run: &AttachedRun, email: &Email) -> Result<String> {
    let mut reply = run.send_email(email).await?;
    if reply.status().as_u16() == 429 {
        let delay = reply
            .headers()
            .get("retry-after")
            .ok_or("missing Retry-After")?;
        tokio::time::sleep(Duration::from_secs(delay.to_str()?.parse()?)).await;
        reply = run.send_email(email).await?;
    }
    if reply.status().as_u16() != 202 {
        return Err(format!("provider returned {}", reply.status()).into());
    }
    #[derive(serde::Deserialize)]
    struct Acknowledgement {
        id: String,
    }
    let id = reply.json::<Acknowledgement>().await?.id;
    if id.trim().is_empty() {
        return Err("empty provider acknowledgement ID".into());
    }
    Ok(id)
}

async fn exercise_responses(run: &Run) -> Result<()> {
    let email = welcome_email();
    if welcome(run.sender(), &email).await? != "email_123" {
        return Err("unexpected provider acknowledgement ID".into());
    }
    let sms = Sms {
        to: "+12025550123".into(),
        text: "Your code is 1234".into(),
    };
    if run.send_sms(&sms).await?.status().as_u16() != 201 {
        return Err("unexpected SMS status".into());
    }
    let attempts = run.attempts().await?;
    let statuses: Vec<_> = attempts.iter().map(|a| a.status).collect();
    if statuses != [429, 202, 201]
        || attempts[0].message != CapturedMessage::Email(email.clone())
        || attempts[1].message != CapturedMessage::Email(email)
        || attempts[2].message != CapturedMessage::Sms(sms)
    {
        return Err("unexpected captured submissions".into());
    }
    Ok(())
}

async fn exercise_loss(run: &Run) -> Result<()> {
    let email = welcome_email();
    if run.send_email(&email).await.is_ok() {
        return Err("expected a connection error".into());
    }
    // Only the test can see the acceptance receipt. The worker observed a transport error.
    let receipts = run.receipts().await?;
    let attempts = run.attempts().await?;
    if receipts.len() != 1
        || receipts[0].provider_accepted != Some(true)
        || attempts.len() != 1
        || attempts[0].message != CapturedMessage::Email(email)
    {
        return Err("expected one submission with simulated provider acceptance".into());
    }
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let base = args
        .next()
        .unwrap_or_else(|| "http://127.0.0.1:3000".into());
    const USAGE: &str = "usage: http_worker [base-url [--responses-only]] | --attached";
    if base == "--attached" {
        if args.next().is_some() {
            return Err(USAGE.into());
        }
        let api = SleepApi::connect(&std::env::var("SLEEPAPI_BASE_URL")?)?;
        let handle = serde_json::from_str(&std::env::var("SLEEPAPI_RUN")?)?;
        let sender = api.attach_run(handle)?;
        let id = welcome(&sender, &welcome_email()).await?;
        println!("{}", json!({"state":"accepted","id":id}));
        return Ok(());
    }
    let responses_only = match args.next().as_deref() {
        None => false,
        Some("--responses-only") if args.next().is_none() => true,
        _ => return Err(USAGE.into()),
    };
    let api = SleepApi::connect(&base)?;
    let run = api
        .create_run(&[
            Step::response(429).retry_after(1),
            Step::response(202).json(json!({"id":"email_123"})),
            Step::response(201),
        ])
        .await?;
    let result = exercise_responses(&run).await;
    run.delete().await?;
    result?;
    println!("Passed email retry and SMS capture.");
    if !responses_only {
        let run = api.create_run(&[Step::accept_then_drop()]).await?;
        let result = exercise_loss(&run).await;
        run.delete().await?;
        result?;
        println!("Passed accepted email with lost reply.");
    }
    Ok(())
}
