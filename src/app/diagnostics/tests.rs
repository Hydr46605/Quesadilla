use futures_util::SinkExt;
use tokio::net::TcpListener;
use tokio::time::timeout;
use tokio_tungstenite::{accept_async, tungstenite::Message};
use torero::{Client, Router};

use super::*;
use crate::config::{AppConfig, EnvironmentValues};

#[tokio::test]
async fn a_stalled_observer_cannot_block_cache_changes_or_commands() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = AppConfig::parse(EnvironmentValues {
        token: Some("fixture"),
        base_url: Some(&format!("http://{}", listener.local_addr().unwrap())),
        cache_entries: Some("2"),
        ..Default::default()
    })
    .unwrap();
    let diagnostics = Diagnostics::new(config.runtime, None);
    let cache = diagnostics.cache.as_ref().unwrap();
    let client = Client::with_origin(config.base_url, config.token).unwrap();
    let (bot, mut events) = diagnostics.attach(Bot::new(client, Router::new()), false);
    let scenario = async {
        let mut socket = accept_async(listener.accept().await.unwrap().0)
            .await
            .unwrap();
        socket
            .send(Message::text(
                r#"{"t":"READY","d":{"servers":[{"id":"1","channels":[]}]}}"#,
            ))
            .await
            .unwrap();
        for (count, status) in [(1, CacheStatus::Ready), (2, CacheStatus::LimitExceeded)] {
            let change = serde_json::json!({"t":"CHANNEL_CREATE","d":{"server_id":"1","id":count.to_string()}});
            socket
                .send(Message::text(change.to_string()))
                .await
                .unwrap();
            // An unmatched command is a processing barrier without any HTTP reply.
            socket.send(Message::text(r#"{"t":"INTERACTION","d":{"id":"42","token":"fixture","kind":"chat","name":"unknown"}}"#)).await.unwrap();
            while diagnostics.metrics.snapshot().unmatched < count {
                tokio::task::yield_now().await;
            }
            assert_eq!(cache.status(), status);
            if count == 1 {
                assert_eq!(cache.usage().entries, 2);
            } else {
                assert!(cache.server_ids().is_none());
            }
        }
    };
    timeout(Duration::from_secs(5), bot.run_until(scenario))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(cache.status(), CacheStatus::Disconnected);
    assert!(matches!(events.recv().await, Some(GatewayEvent::Ready(_))));
    assert!(events.recv().await.is_none());
    let metrics = diagnostics.metrics.snapshot();
    assert_eq!(metrics.accepted, 2);
    assert_eq!(metrics.observer_full, 0);
    assert_eq!(metrics.answered, 0);
}
