use std::collections::HashSet;

use tokio::sync::mpsc;
use torero::events::GatewayEvent;
use torero::ids::ServerId;

pub(super) async fn observe(mut events: mpsc::Receiver<GatewayEvent>) {
    let mut installations = ServerInstallations::default();
    while let Some(event) = events.recv().await {
        match event {
            GatewayEvent::Ready(ready) => {
                let server_count = installations.replace(ready.into_server_ids());
                tracing::info!(server_count, "gateway is ready");
            }
            GatewayEvent::ServerCreated(id) => {
                let server_count = installations.insert(id);
                tracing::info!(server_count, "server installation added");
            }
            GatewayEvent::ServerDeleted(id) => {
                let server_count = installations.remove(&id);
                tracing::info!(server_count, "server installation removed");
            }
            _ => {}
        }
    }
}

#[derive(Default)]
struct ServerInstallations {
    server_ids: HashSet<ServerId>,
}

impl ServerInstallations {
    fn replace(&mut self, server_ids: HashSet<ServerId>) -> usize {
        self.server_ids = server_ids;
        self.server_ids.len()
    }

    fn insert(&mut self, server_id: ServerId) -> usize {
        self.server_ids.insert(server_id);
        self.server_ids.len()
    }

    fn remove(&mut self, server_id: &ServerId) -> usize {
        self.server_ids.remove(server_id);
        self.server_ids.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ready_replaces_the_visible_installation_set() {
        let mut installations = ServerInstallations::default();
        installations.insert(server_id("1"));
        let replacement: HashSet<_> = [server_id("2"), server_id("3")].into_iter().collect();

        let server_count = installations.replace(replacement.clone());

        assert_eq!(server_count, 2);
        assert_eq!(installations.server_ids, replacement);
    }

    #[test]
    fn lifecycle_events_insert_remove_and_ignore_repeated_removal() {
        let mut installations = ServerInstallations::default();
        let server_id = server_id("2");

        assert_eq!(installations.insert(server_id.clone()), 1);
        assert_eq!(installations.insert(server_id.clone()), 1);
        assert!(installations.server_ids.contains(&server_id));
        assert_eq!(installations.remove(&server_id), 0);
        assert_eq!(installations.remove(&server_id), 0);
        assert!(!installations.server_ids.contains(&server_id));
    }

    fn server_id(value: &str) -> ServerId {
        ServerId::parse(value).expect("valid server id")
    }
}
