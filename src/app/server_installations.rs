use std::collections::HashSet;
use std::sync::{RwLock, RwLockWriteGuard};

use crate::matador::ids::ServerId;

#[derive(Default)]
pub(crate) struct ServerInstallations {
    server_ids: RwLock<HashSet<ServerId>>,
}

impl ServerInstallations {
    pub(crate) fn replace(&self, server_ids: HashSet<ServerId>) -> usize {
        let server_count = server_ids.len();
        *self.write_server_ids() = server_ids;
        server_count
    }

    pub(crate) fn insert(&self, server_id: ServerId) -> usize {
        let mut server_ids = self.write_server_ids();
        server_ids.insert(server_id);
        server_ids.len()
    }

    pub(crate) fn remove(&self, server_id: &ServerId) -> usize {
        let mut server_ids = self.write_server_ids();
        server_ids.remove(server_id);
        server_ids.len()
    }

    fn write_server_ids(&self) -> RwLockWriteGuard<'_, HashSet<ServerId>> {
        self.server_ids
            .write()
            .unwrap_or_else(|error| error.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ready_replaces_the_visible_installation_set() {
        let installations = ServerInstallations::default();
        installations.insert(server_id("1"));
        let replacement: HashSet<_> = [server_id("2"), server_id("3")].into_iter().collect();

        let server_count = installations.replace(replacement.clone());

        assert_eq!(server_count, 2);
        assert_eq!(visible_server_ids(&installations), replacement);
    }

    #[test]
    fn lifecycle_events_insert_remove_and_ignore_repeated_removal() {
        let installations = ServerInstallations::default();
        let server_id = server_id("2");

        assert_eq!(installations.insert(server_id.clone()), 1);
        assert_eq!(installations.insert(server_id.clone()), 1);
        assert!(visible_server_ids(&installations).contains(&server_id));
        assert_eq!(installations.remove(&server_id), 0);
        assert_eq!(installations.remove(&server_id), 0);
        assert!(!visible_server_ids(&installations).contains(&server_id));
    }

    fn visible_server_ids(installations: &ServerInstallations) -> HashSet<ServerId> {
        installations
            .server_ids
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    fn server_id(value: &str) -> ServerId {
        ServerId::parse(value).expect("valid server id")
    }
}
