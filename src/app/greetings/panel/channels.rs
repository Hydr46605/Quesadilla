use torero::components::{Button, Menu, MenuChoice};
use torero::ids::{MatadorId, ServerId};
use torero::{Context, Reply, Result};

use super::{Greeting, Screen, ServerSettings, view::control};
use crate::app::icon::{Icon, Icons};
use crate::app::ui;

const PAGE_SIZE: usize = 25;

pub(super) struct Page {
    index: usize,
    more: bool,
    offered: Vec<MatadorId>,
}

impl Page {
    pub fn adjacent(&self, action: &str) -> Option<usize> {
        match action {
            "next" if self.more => Some(self.index + 1),
            "prev" => self.index.checked_sub(1),
            _ => None,
        }
    }

    pub fn selection(&self, values: &[String]) -> Option<&MatadorId> {
        let [value] = values else { return None };
        self.offered.iter().find(|id| id.as_str() == value)
    }
}

pub(super) fn missing() -> Reply {
    ui::note(
        "Channel unavailable",
        "Nothing changed. Reopen /config and choose a channel I can still see.",
    )
}

pub(super) fn available(
    settings: &ServerSettings,
    server: &ServerId,
    here: &MatadorId,
    dest: &MatadorId,
) -> bool {
    dest == here
        || settings
            .admins
            .directory
            .server(server)
            .is_some_and(|s| s.text_channels().contains_key(dest))
}

fn safe_name(name: &str) -> String {
    name.chars()
        .filter(|c| !matches!(c, '@' | '<' | '>' | '\n' | '\r'))
        .take(48)
        .collect()
}

pub(super) fn label(
    settings: &ServerSettings,
    server: &ServerId,
    here: &MatadorId,
    dest: &MatadorId,
) -> String {
    if here == dest {
        return "this channel".into();
    }
    settings
        .admins
        .directory
        .server(server)
        .and_then(|s| {
            s.text_channels()
                .get(dest)
                .map(|name| format!("#{}", safe_name(name)))
        })
        .unwrap_or_else(|| "another channel (not listed)".into())
}

pub(super) fn choose(
    settings: &ServerSettings,
    ctx: &Context,
    greeting: Greeting,
    index: usize,
) -> Result<(Screen, Reply)> {
    let ids = ctx.ids();
    let server = ids.server_id.as_ref().expect("validated panel scope");
    let here = ids.channel_id.as_ref().expect("validated panel channel");
    let snapshot = settings.admins.directory.server(server);
    let mut rows: Vec<_> = snapshot
        .iter()
        .flat_map(|s| s.text_channels())
        .filter(|(id, _)| *id != here)
        .collect();
    rows.sort_unstable_by_key(|(id, name)| (name.as_str(), id.as_str()));
    let current = String::new();
    rows.insert(0, (here, &current));
    let index = index.min((rows.len() - 1) / PAGE_SIZE);
    let pages = rows.len().div_ceil(PAGE_SIZE);
    let start = index * PAGE_SIZE;
    let end = (start + PAGE_SIZE).min(rows.len());
    let mut choices = Vec::new();
    let mut offered = Vec::new();
    for (i, &(id, name)) in rows.iter().enumerate().take(end).skip(start) {
        let mut title = if id == here {
            "This channel".to_owned()
        } else {
            format!("#{}", safe_name(name))
        };
        if i > 0 && (rows[i - 1].1 == name || rows.get(i + 1).is_some_and(|row| row.1 == name)) {
            title.push_str(&format!(" ({id})"));
        }
        choices.push(MenuChoice::new(id.as_str(), title)?);
        offered.push(id.clone());
    }
    let page = Page {
        index,
        more: end < rows.len(),
        offered,
    };
    let nonce = ctx.interaction_id();
    let text = if rows.len() == 1 {
        "I can't see other text channels right now. You can also open /config in the destination channel."
    } else {
        "Choose where I'll post. You'll see a preview before anything changes."
    };
    let icons = Icons::lookup(Some(&settings.admins.directory), Some(server));
    let mut reply = ui::note(
        &format!("{} channel", greeting.kind.label()),
        &icons.text(Icon::Channel, text),
    )
    .update()
    .with_menu(Menu::new(
        control("destination", nonce)?,
        Some(format!("Choose a channel ({}/{pages})", index + 1)),
        choices,
    )?);
    if index > 0 {
        reply = reply.with_button(Button::action(control("prev", nonce)?, "Previous")?);
    }
    if page.more {
        reply = reply.with_button(Button::action(control("next", nonce)?, "Next")?);
    }
    reply = reply.with_button(Button::action(control("back", nonce)?, "Back")?);
    Ok((Screen::Channels(greeting, page), reply))
}
