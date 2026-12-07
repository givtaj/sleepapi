use sleepapi_sim::{Email, Message, MessageRun, SendError, Sms, Step};

#[test]
fn rust_application_observes_one_response_per_submission_and_can_inspect_both_payloads() {
    let mut run = MessageRun::new(vec![
        Step::response(429).retry_after(2),
        Step::response(202).json(serde_json::json!({"id":"email_123"})),
    ])
    .unwrap();
    let email = Email {
        to: "ada@example.test".into(),
        subject: "Welcome".into(),
        text: "Hello".into(),
    };
    assert_eq!(
        run.send_email(email.clone()).unwrap().headers["retry-after"],
        "2"
    );
    let reply = run.send_email(email.clone()).unwrap();
    assert_eq!(reply.status, 202);
    assert_eq!(reply.body, r#"{"id":"email_123"}"#);
    assert_eq!(
        run.send_email(email.clone()).unwrap_err(),
        SendError::Exhausted
    );
    assert!(
        run.attempts()
            .iter()
            .all(|a| a.message == Message::Email(email.clone()))
    );
}

#[test]
fn accepted_sms_can_have_a_lost_reply_and_is_retained_before_eviction() {
    let mut sequence = vec![Step::accept_then_drop()];
    sequence.extend((0..32).map(|_| Step::response(202)));
    let mut run = MessageRun::new(sequence).unwrap();
    let sms = Sms {
        to: "+15550100".into(),
        text: "hello".into(),
    };
    assert_eq!(run.send_sms(sms.clone()).unwrap_err(), SendError::LostReply);
    assert_eq!(run.receipts()[0].provider_accepted, Some(true));
    for _ in 0..32 {
        run.send_sms(sms.clone()).unwrap();
    }
    assert_eq!(run.attempts().len(), 32);
    assert_eq!(run.receipts()[0].attempt, 2);
}
