use torero::components::{Button, Card};
use torero::ids::MatadorId;
use torero::{Context, Reply, Result};

use super::view::control;
use super::{Owner, Panel, Step};
use crate::app::commands::{ANNOUNCE, HELP};
use crate::app::icon::Icon;
use crate::app::language::{Language, tr};
use crate::app::ui;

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
                tr("Roles", "Ruoli"),
                icons.text(
                    Icon::Roles,
                    tr(
                        "Assign roles on join or let members choose.",
                        "Assegna ruoli all'ingresso o lascia che i membri scelgano.",
                    ),
                ),
            )
            .field(
                tr("Moderation", "Moderazione"),
                icons.text(
                    Icon::Shield,
                    tr(
                        "Review warnings and Matador's automatic filters.",
                        "Gestisci gli avvisi e i filtri automatici di Matador.",
                    ),
                ),
            )
            .field(
                tr("Security", "Sicurezza"),
                icons.text(
                    Icon::Shield,
                    tr(
                        "Verification, log channels, anti-raid and lockdown.",
                        "Verifica, canali di log, anti-raid e lockdown.",
                    ),
                ),
            )
            .field(
                tr("Ticket", "Ticket"),
                icons.text(
                    Icon::Ticket,
                    tr(
                        "Create a public panel, customize topics and choose operators.",
                        "Personalizza il pannello, le categorie e lo staff.",
                    ),
                ),
            )
            .field(
                tr("Automation", "Automazioni"),
                icons.text(
                    Icon::Notice,
                    tr(
                        "Schedule recurring posts and release updates.",
                        "Programma post ricorrenti e aggiornamenti del bot.",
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
            .field(tr("Language", "Lingua"), Language::current().name());
        let mut reply = ui::private(ui::illustrated(
            intro,
            self.settings.settings_art.as_deref(),
        )?)
        .with_card(options)
        .with_button(Button::action(
            control("greetings", id)?,
            tr("Auto messages", "Messaggi automatici"),
        )?)
        .with_button(ui::button("roles:settings", tr("Roles", "Ruoli")))
        .with_button(ui::button(
            "roles:panel",
            tr("Role panels", "Pannelli ruoli"),
        ))
        .with_button(ui::button(
            "verify:settings",
            tr("Verification", "Verifica"),
        ))
        .with_button(ui::button(
            "guard:routes:0",
            tr("Log channels", "Canali di log"),
        ))
        .with_button(ui::button("moderate", tr("Moderation", "Moderazione")))
        .with_button(ui::button("desk:settings", tr("Ticket", "Ticket")))
        .with_button(ui::button(
            "posts",
            tr("Recurring posts", "Post ricorrenti"),
        ))
        .with_button(ui::button(
            "updates",
            tr("Bot updates", "Aggiornamenti bot"),
        ))
        .with_button(ui::button("desk:faq", "FAQ"))
        .with_button(ui::button(
            "layout",
            tr("Templates & backups", "Modelli e backup"),
        ));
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
        reply = reply
            .with_button(Button::action(
                control("guide", id)?,
                tr("Checklist", "Riepilogo"),
            )?)
            .with_button(ui::button(
                "utility-bot",
                tr("Bot permissions", "Permessi del bot"),
            ))
            .with_button(ui::button("guard", tr("Security", "Sicurezza")));
        self.show_step(ctx, owner, channel, Step::Start, reply)
            .await
    }
}
