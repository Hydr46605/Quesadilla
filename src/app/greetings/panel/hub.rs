use torero::components::{Button, Card};
use torero::ids::MatadorId;
use torero::{Context, Reply, Result};

use super::view::control;
use super::{Owner, Panel, Step, unavailable};
use crate::app::commands::{ANNOUNCE, HELP};
use crate::app::greetings::SETUP;
use crate::app::icon::Icon;
use crate::app::language::tr;
use crate::app::{ui, utility};

impl Panel {
    pub(super) async fn start(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
    ) -> Result<Reply> {
        let id = ctx.interaction_id();
        let icons = self.icons_for(&owner.0);
        let publish = self.settings.publishers.authorized_scope(ctx).is_some();
        let intro = Card::new()
            .title(tr("Set up Quesadilla", "Configura Quesadilla"))
            .text(icons.text(
                Icon::Home,
                tr(
                    "Where would you like to start? You can come back to any section with /setup.",
                    "Da dove partiamo? Puoi tornare qui quando vuoi con /setup.",
                ),
            ));
        let mut options = Card::new()
            .title(tr("Your server", "Il tuo server"))
            .field(
                tr("Messages", "Messaggi"),
                icons.text(
                    Icon::Happy,
                    tr(
                        "Welcome new members or say goodbye.",
                        "Accogli chi entra e saluta chi se ne va.",
                    ),
                ),
            )
            .field(
                tr("Utility", "Strumenti"),
                icons.text(
                    Icon::Settings,
                    tr(
                        "Find IDs, check server details and configure /clear.",
                        "Trova gli ID, controlla il server e configura /clear.",
                    ),
                ),
            );
        if publish {
            options = options.field(
                tr("Notices", "Annunci"),
                icons.text(
                    Icon::Notice,
                    tr(
                        "Draft a post for this channel.",
                        "Prepara un annuncio per questo canale.",
                    ),
                ),
            );
        }
        let pack = match icons.count() {
            Some(count) => format!(
                "{count}/{} {}",
                Icon::ALL.len(),
                tr("available", "disponibili")
            ),
            None => tr("Preview the emoji pack.", "Guarda le emoji di Quesadilla.").to_owned(),
        };
        options = options
            .field(tr("Icons", "Icone"), icons.text(Icon::Wink, &pack))
            .field(tr("Language", "Lingua"), tr("English", "Italiano"));
        let mut reply = ui::private(ui::illustrated(
            intro,
            self.settings.settings_art.as_deref(),
        )?)
        .with_card(options)
        .with_button(Button::action(
            control("greetings", id)?,
            tr("Auto messages", "Messaggi automatici"),
        )?)
        .with_button(Button::action(
            control("tools", id)?,
            tr("Utility", "Strumenti"),
        )?);
        if publish {
            reply = reply.with_button(ui::button(ANNOUNCE, tr("Draft notice", "Scrivi annuncio")));
        }
        reply = reply
            .with_button(Button::action(control("icons", id)?, tr("Icons", "Icone"))?)
            .with_button(Button::action(
                control("language", id)?,
                tr("Language", "Lingua"),
            )?)
            .with_button(ui::button(HELP, tr("Help", "Guida")));
        self.show_step(ctx, owner, channel, Step::Start, reply)
            .await
    }

    pub(super) async fn tools(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
    ) -> Result<Reply> {
        let Ok(policy) = self.store.clear_policy(&owner.0).await else {
            return Ok(unavailable());
        };
        let (action, label, status) = if !policy.enabled {
            (
                "enable",
                tr("Enable /clear", "Abilita /clear"),
                tr("Off", "Disattivato"),
            )
        } else {
            (
                "disable",
                tr("Disable /clear", "Disabilita /clear"),
                tr("On", "Attivo"),
            )
        };
        let card = Card::new()
            .title(format!("/clear · {status}"))
            .text(tr(
                "Try /clear count:5 to review five recent messages. Only authorized admins can confirm deletion. Pinned messages are skipped. Limit: 10.",
                "Con /clear count:5 controlli gli ultimi 5 messaggi. Solo un amministratore autorizzato può confermare la rimozione. Puoi selezionare fino a 10 messaggi. Quelli fissati restano.",
            ))
            .footer(tr("This switch never deletes messages.","Cambiare questa impostazione non elimina nulla."));
        let reply = utility::overview(&self.settings, true)?
            .with_card(card)
            .with_button(Button::action(
                control(action, ctx.interaction_id())?,
                label,
            )?)
            .with_button(ui::button(SETUP, tr("← Setup", "← Configurazione")));
        self.show_step(ctx, owner, channel, Step::Tools(policy), reply)
            .await
    }
}
