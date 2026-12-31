//! How often does a connected client still get a reply after the drop, on a busy machine?
use sleepapi::Sim;

#[tokio::test(flavor = "multi_thread")]
async fn count() {
    let (mut answered, mut captured, rounds) = (0, 0, 1500);
    for _ in 0..rounds {
        let sim = Sim::new();
        let server = sim.serve().await.unwrap();
        let url = server.url();
        let client = reqwest::Client::new();
        client
            .post(&url)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        drop(server);
        answered += usize::from(client.post(&url).send().await.is_ok());
        captured += usize::from(sim.request().sent().len() > 1);
    }
    println!("RACE answered {answered}, captured {captured} of {rounds}");
}
