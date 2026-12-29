use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use torero::events::ServerSnapshot;
use torero::ids::ServerId;
use torero::resources::ChannelKind;

use crate::app::language::tr;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub(super) enum Kind {
    Role,
    Category,
    Text,
    Voice,
    Announcement,
    Forum,
    Stage,
}

impl Kind {
    pub fn channel(self) -> Option<ChannelKind> {
        Some(match self {
            Self::Role => return None,
            Self::Category => ChannelKind::Category,
            Self::Text => ChannelKind::Text,
            Self::Voice => ChannelKind::Voice,
            Self::Announcement => ChannelKind::Announcement,
            Self::Forum => ChannelKind::Forum,
            Self::Stage => ChannelKind::Stage,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Role => tr("Role", "Ruolo"),
            Self::Category => tr("Category", "Categoria"),
            Self::Text => tr("Text", "Testo"),
            Self::Voice => tr("Voice", "Voce"),
            Self::Announcement => tr("News", "Annunci"),
            Self::Forum => tr("Forum", "Forum"),
            Self::Stage => tr("Stage", "Palco"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Item {
    pub kind: Kind,
    pub name: String,
    pub parent: Option<String>,
}

impl Item {
    pub fn key(&self) -> String {
        key(self.kind == Kind::Role, &self.name)
    }
}

fn key(role: bool, name: &str) -> String {
    format!(
        "{}:{}",
        if role { "r" } else { "c" },
        name.trim().to_lowercase()
    )
}

pub(super) fn valid(name: &str) -> bool {
    !name.trim().is_empty()
        && name.trim() == name
        && name.chars().count() <= 80
        && !name.chars().any(|c| {
            c.is_control()
                || matches!(c,'@'|'<'|'>'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
}

#[derive(Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Layout {
    pub items: Vec<Item>,
    pub skipped: usize,
}

impl Layout {
    pub fn normalize(&mut self) {
        let mut seen = HashSet::new();
        let before = self.items.len();
        self.items
            .retain(|item| valid(&item.name) && seen.insert(item.key()));
        self.skipped += before - self.items.len();
        self.items.sort_by_key(|item| match item.kind {
            Kind::Category => 0,
            Kind::Role => 2,
            _ => 1,
        });
    }

    pub fn capture(server: &ServerSnapshot, id: &ServerId) -> Option<Self> {
        let mut result = Self::default();
        let channels = server.channel_ids()?;
        if channels.len() + server.roles()?.len() > 750 {
            return None;
        }
        let mut categories = HashMap::new();
        for channel in channels {
            let info = server.channel_description(channel)?;
            if info.kind == "category"
                && info.parent_id.is_none()
                && valid(&info.name)
                && server.channel_has_overwrites(channel) == Some(false)
            {
                categories.insert(channel, &info.name);
            }
        }
        for channel in channels {
            let info = server.channel_description(channel)?;
            let kind = match info.kind.as_str() {
                "text" => Kind::Text,
                "voice" => Kind::Voice,
                "category" => Kind::Category,
                "announcement" => Kind::Announcement,
                "forum" => Kind::Forum,
                "stage" => Kind::Stage,
                _ => {
                    result.skipped += 1;
                    continue;
                }
            };
            let parent = info
                .parent_id
                .as_ref()
                .and_then(|p| categories.get(p).copied())
                .cloned();
            if server.channel_has_overwrites(channel) != Some(false)
                || info.parent_id.is_some() && parent.is_none()
            {
                result.skipped += 1;
                continue;
            }
            result.items.push(Item {
                kind,
                name: info.name.clone(),
                parent,
            });
        }
        for role in server
            .roles()?
            .keys()
            .filter(|role| role.as_str() != id.as_str())
        {
            result.items.push(Item {
                kind: Kind::Role,
                name: server.role_name(role)?.into(),
                parent: None,
            });
        }
        result.items.sort_by_key(Item::key);
        result.normalize();
        Some(result)
    }
}

pub(super) fn existing(server: &ServerSnapshot) -> Option<HashSet<String>> {
    let mut keys = HashSet::new();
    for id in server.channel_ids()? {
        keys.insert(key(false, &server.channel_description(id)?.name));
    }
    for id in server.roles()?.keys() {
        keys.insert(key(true, server.role_name(id)?));
    }
    Some(keys)
}
