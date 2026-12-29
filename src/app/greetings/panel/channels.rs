use torero::components::{Button, Card, Menu, MenuChoice};
use torero::ids::{MatadorId, ServerId};
use torero::{Context, Reply, Result};

use super::{Greeting, Plan, Screen, ServerSettings, view::control};
use crate::app::icon::{Icon, Icons};
use crate::app::language::tr;
use crate::app::ui;

const PAGE_SIZE: usize = 25;

pub(super) struct Page {
    pub guided: bool,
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
    plan: Option<&Plan>,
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
        guided: plan.is_some(),
        index,
        more: end < rows.len(),
        offered,
    };
    let nonce = ctx.interaction_id();
    let text = if rows.len() == 1 {
        tr(
            "Only this channel is visible. Select it to preview the message.",
            "Vedo solo questo canale. Selezionalo per vedere l'anteprima.",
        )
    } else {
        tr(
            "Pick a destination below. Only you will see the preview.",
            "Scegli il canale dal menu. L'anteprima la vedrai solo tu.",
        )
    };
    let icons = Icons::lookup(Some(&settings.admins.directory), Some(server));
    let mut card = Card::new()
        .title(greeting.kind.question())
        .text(icons.text(Icon::Channel, text));
    if let Some(wizard) = plan {
        card = card.footer(wizard.progress(greeting.kind));
    }
    let mut reply = ui::private(ui::illustrated(card, settings.channel_art.as_deref())?)
        .update()
        .with_menu(Menu::new(
            control("destination", nonce)?,
            Some(if pages == 1 {
                tr("Choose a channel", "Scegli un canale").into()
            } else {
                format!(
                    "{} ({}/{pages})",
                    tr("Choose a channel", "Scegli un canale"),
                    index + 1
                )
            }),
            choices,
        )?);
    if page.guided && available(settings, server, here, &greeting.channel) {
        let name = label(settings, server, here, &greeting.channel);
        let title = if greeting.channel == *here {
            if name.starts_with('#') && name.chars().count() <= 20 {
                format!("{} {name}", tr("Use", "Usa"))
            } else {
                tr("Use this channel", "Usa questo canale").to_owned()
            }
        } else if name.chars().count() <= 20 {
            format!("{} {name}", tr("Keep", "Mantieni"))
        } else {
            tr("Keep selected channel", "Mantieni il canale scelto").into()
        };
        reply = reply.with_button(Button::action(control("use", nonce)?, title)?);
    }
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
        tr("← Back", "← Indietro"),
    )?);
    Ok((Screen::Channels(greeting, page), reply))
}
