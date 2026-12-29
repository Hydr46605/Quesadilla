use std::collections::{HashMap, HashSet};
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use super::model::{Item, Kind, Layout, valid};

const LIMIT: usize = 512 * 1024;

pub(super) fn code(raw: &str) -> Option<&str> {
    let raw = raw.trim().trim_end_matches('/');
    let value = [
        "https://discord.new/",
        "https://discord.com/template/",
        "discord.new/",
    ]
    .iter()
    .find_map(|prefix| raw.strip_prefix(prefix))
    .unwrap_or(raw);
    ((2..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')))
    .then_some(value)
}

pub(super) async fn fetch(raw: &str) -> Option<Layout> {
    let code = code(raw)?;
    let client = reqwest::Client::builder()
        .https_only(true)
        .user_agent(concat!(
            "Quesadilla/",
            env!("CARGO_PKG_VERSION"),
            " (Discord template import)"
        ))
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(2))
        .build()
        .ok()?;
    download(
        &client,
        &format!("https://discord.com/api/v10/guilds/templates/{code}"),
        code,
    )
    .await
}

async fn download(client: &reqwest::Client, endpoint: &str, code: &str) -> Option<Layout> {
    let mut response = client.get(endpoint).send().await.ok()?;
    if response.status() != 200 || response.content_length().is_some_and(|n| n > LIMIT as u64) {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if chunk.len() > LIMIT - bytes.len() {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    let template: Template = serde_json::from_slice(&bytes).ok()?;
    (template.code == code).then_some(())?;
    template.serialized_source_guild.layout()
}

#[derive(Deserialize)]
struct Template {
    code: String,
    serialized_source_guild: Guild,
}

#[derive(Deserialize)]
struct Guild {
    roles: Vec<Role>,
    channels: Vec<Channel>,
}

#[derive(Deserialize)]
struct Role {
    id: Value,
    name: String,
    #[serde(default)]
    managed: bool,
}

#[derive(Deserialize)]
struct Channel {
    id: Value,
    name: String,
    #[serde(rename = "type")]
    kind: u32,
    parent_id: Option<Value>,
    permission_overwrites: Option<Vec<Value>>,
    #[serde(default)]
    nsfw: bool,
}

fn id(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

impl Channel {
    fn portable(&self) -> bool {
        !self.nsfw
            && self
                .permission_overwrites
                .as_ref()
                .is_some_and(Vec::is_empty)
            && valid(&self.name)
    }
}

impl Guild {
    fn layout(self) -> Option<Layout> {
        if self.channels.len() > 500 || self.roles.len() > 250 {
            return None;
        }
        let mut layout = Layout::default();
        let mut categories = HashMap::new();
        let mut seen = HashSet::new();
        for c in &self.channels {
            let channel = id(&c.id)?;
            if !seen.insert(channel) {
                return None;
            }
            if c.kind == 4 && c.parent_id.is_none() && c.portable() {
                categories.insert(channel, c.name.clone());
            }
        }
        for c in self.channels {
            let parent = c
                .parent_id
                .as_ref()
                .and_then(id)
                .and_then(|p| categories.get(&p))
                .cloned();
            if !c.portable() || c.parent_id.is_some() && (parent.is_none() || c.kind == 4) {
                layout.skipped += 1;
                continue;
            }
            let kind = match c.kind {
                0 => Kind::Text,
                2 => Kind::Voice,
                4 => Kind::Category,
                5 => Kind::Announcement,
                13 => Kind::Stage,
                15 => Kind::Forum,
                _ => {
                    layout.skipped += 1;
                    continue;
                }
            };
            layout.items.push(Item {
                kind,
                name: c.name,
                parent,
            });
        }
        seen.clear();
        for role in self.roles {
            let role_id = id(&role.id)?;
            if !seen.insert(role_id) {
                return None;
            }
            if role.managed || role_id == 0 || role.name == "@everyone" {
                layout.skipped += 1;
                continue;
            }
            layout.items.push(Item {
                kind: Kind::Role,
                name: role.name,
                parent: None,
            });
        }
        layout.normalize();
        Some(layout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use wiremock::{Mock, MockServer, ResponseTemplate, matchers::method};

    #[test]
    fn ambiguous_resource_ids_cancel_the_entire_preview() {
        for (roles, channels) in [
            (
                json!([{"id":1,"name":"A"},{"id":"1","name":"B"}]),
                json!([]),
            ),
            (
                json!([]),
                json!([{"id":"2","name":"X","type":0},{"id":2,"name":"Y","type":4}]),
            ),
        ] {
            let guild: Guild =
                serde_json::from_value(json!({"roles":roles,"channels":channels})).unwrap();
            assert!(guild.layout().is_none());
        }
    }

    #[tokio::test]
    async fn imports_public_structure_without_discord_permissions_or_private_descendants() {
        for bad in [
            "https://example.org/a",
            "https://discord.new/a?x",
            "a/b",
            "../secret",
            "https://discord.new/x#@foo",
        ] {
            assert!(code(bad).is_none())
        }
        assert_eq!(code("https://discord.new/Test_42/"), Some("Test_42"));
        let http = MockServer::start().await;
        let body = json!({"code":"Test_42","serialized_source_guild":{
            "roles":[{"id":"0","name":"@everyone"},{"id":1,"name":"Host","permissions":"8"}],
            "channels":[{"id":1,"type":4,"name":"Staff","permission_overwrites":[{}]},
            {"id":2,"type":0,"name":"private","parent_id":"1","permission_overwrites":[]},
            {"id":3,"type":4,"name":"Music","permission_overwrites":[]},
            {"id":4,"type":2,"name":"Jam","parent_id":3,"permission_overwrites":[]},
            {"id":5,"type":0,"name":"unknown"},{"id":6,"type":0,"name":"jam","permission_overwrites":[]}]
        }});
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .expect(1)
            .mount(&http)
            .await;
        let layout = download(&reqwest::Client::new(), &http.uri(), "Test_42")
            .await
            .unwrap();
        assert_eq!(layout.items.len(), 3);
        assert_eq!(layout.items[1].parent.as_deref(), Some("Music"));
        assert_eq!(layout.items[2].kind, Kind::Role);
        assert_eq!(layout.skipped, 5);
        assert!(
            http.received_requests().await.unwrap()[0]
                .headers
                .get("authorization")
                .is_none()
        );
    }
}
