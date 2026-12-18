//! Own each engine child even when an assertion fails.
use axiom_background::Client;
use std::{path::Path, process::Child, time::Duration};
use tokio::time::{sleep, timeout};

pub struct Host(pub Child);

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub async fn connect(dir: &Path) -> Client {
    timeout(Duration::from_secs(15), async {
        loop {
            if let Ok(client) = Client::attach(dir).await
                && client.status().await.is_ok_and(|s| !s.reconciling)
            {
                break client;
            }
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("engine failed to accept connections")
}
