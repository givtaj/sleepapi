//! An ordinary Rust application can inject an in-process sender into its worker.
use sleepapi_client::embedded::{Email, MessageRun, Reply, SendError, Sms, Step};

fn welcome(mut send: impl FnMut(Email) -> Result<Reply, SendError>) -> Result<Reply, SendError> {
    send(Email {
        to: "ada@example.test".into(),
        subject: "Welcome".into(),
        text: "Hello Ada".into(),
    })
}

fn main() -> Result<(), SendError> {
    let mut email = MessageRun::new(vec![Step::accept_then_drop()])?;
    assert_eq!(
        welcome(|message| email.send_email(message)).unwrap_err(),
        SendError::LostReply
    );
    assert_eq!(email.attempts().len(), 1);
    assert_eq!(email.receipts()[0].provider_accepted, Some(true));

    let mut sms = MessageRun::new(vec![Step::response(202)])?;
    let reply = sms.send_sms(Sms {
        to: "+12025550123".into(),
        text: "Hello Ada".into(),
    })?;
    assert_eq!(reply.status, 202);
    println!("Passed in-process email acceptance and SMS capture.");
    Ok(())
}
