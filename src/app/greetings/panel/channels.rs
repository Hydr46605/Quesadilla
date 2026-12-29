use torero::components::{Button, Menu, MenuChoice};
use torero::ids::{MatadorId, ServerId};
use torero::{Context, Reply, Result};

use super::{Greeting, Screen, ServerSettings, view::control};
use crate::app::icon::{Icon, Icons};
use crate::app::language::tr;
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
        tr("Channel unavailable", "Canale non disponibile"),
        tr(
            "Nothing changed. Open /setup or /config and pick another channel.",
            "Non ho salvato modifiche. Riapri /setup o /config e scegli un altro canale.",
        ),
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
    settings
        .admins
        .directory
        .server(server)
        .and_then(|s| {
            s.text_channels()
                .get(dest)
                .map(|name| format!("#{}", safe_name(name)))
        })
        .unwrap_or_else(|| {
            if here == dest {
                tr("this channel", "questo canale")
            } else {
                tr("another channel (not listed)", "un canale non in elenco")
            }
            .to_owned()
        })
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
            label(settings, server, here, here)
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
        tr(
            "I can only see this channel. You can open /config in another text channel.",
            "Vedo solo questo canale. Puoi aprire /config in un altro canale di testo.",
        )
    } else {
        tr(
            "Pick a channel to preview the greeting there. I won't send a message now.",
            "Scegli il canale di destinazione. L'anteprima rimane privata.",
        )
    };
    let icons = Icons::lookup(Some(&settings.admins.directory), Some(server));
    let mut reply = ui::note(
        &format!("{}: {}", tr("Channel", "Canale"), greeting.kind.label()),
        &icons.text(Icon::Channel, text),
    )
    .update()
    .with_menu(Menu::new(
        control("destination", nonce)?,
        Some(format!(
            "{} ({}/{pages})",
            tr("Choose a channel", "Scegli un canale"),
            index + 1
        )),
        choices,
    )?);
    if index > 0 {
        reply = reply.with_button(Button::action(
            control("prev", nonce)?,
            tr("Previous", "Precedente"),
        )?);
    }
    if page.more {
        reply = reply.with_button(Button::action(
            control("next", nonce)?,
            tr("Next", "Successiva"),
        )?);
    }
    reply = reply.with_button(Button::action(
        control("back", nonce)?,
        tr("Back", "Indietro"),
    )?);
    Ok((Screen::Channels(greeting, page), reply))
}
