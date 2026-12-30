use torero::components::Card;
use torero::ids::MatadorId;
use torero::{Context, Reply};

use super::super::{Desk, Prompt, Template, editor};
use super::{RoomConfig, valid_prefix};
use crate::app::guard::picker;
use crate::app::language::tr;
use crate::app::session::{self, Scope};
use crate::app::ui;

/// Carried in the pending slot across the category, role and prefix steps.
/// Every step embeds the interaction nonce it was offered at; a stale click
/// fails the take and dies.
#[derive(Clone)]
pub struct RoomSetup {
    pub category: Option<MatadorId>,
    pub staff: Option<MatadorId>,
    pub prefix: Option<String>,
    pub archive_category: Option<MatadorId>,
    pub transcript: bool,
    pub revision: i64,
}

fn explain() -> &'static str {
    tr(
        "Each ticket gets a private channel. The bot needs Manage channels and Manage roles; the Server members toggle must stay on. The staff role reads every channel, including archives.",
        "Ogni ticket ha un canale privato. Il bot richiede Gestione canali e Gestione ruoli; l'interruttore Membri del server deve restare attivo. Il ruolo staff legge ogni canale, archivio incluso.",
    )
}

fn slug_hint() -> &'static str {
    tr(
        "2–16 lowercase letters, digits or hyphens (ticket)",
        "2–16 lettere minuscole, cifre o trattini (ticket)",
    )
}

impl Desk {
    pub async fn valid_room_config(&self, scope: &Scope, config: &RoomConfig) -> bool {
        let Some(server) = self.settings.admins.directory.server(&scope.server) else {
            return false;
        };
        let category = server.channel_description(&config.category);
        if category.is_none_or(|c| c.kind != "category") {
            return false;
        }
        if config.staff.as_str() == scope.server.as_str()
            || !server
                .roles()
                .is_some_and(|roles| roles.contains_key(&config.staff))
        {
            return false;
        }
        let reserved = crate::app::guard::reserved(&self.tickets.0, &scope.server, &config.staff)
            .await
            .unwrap_or(true);
        let offered = crate::app::roles::offered(&self.tickets.0, &scope.server, &config.staff)
            .await
            .unwrap_or(true);
        if reserved || offered {
            return false;
        }
        let Some(bot) = self.settings.admins.directory.bot_id() else {
            return false;
        };
        // Explicit missing-permission evidence rejects the setup, but an
        // Administrator bot needs no explicit manage flags.
        if let Some(bits) = server.listed_role_bits(&bot) {
            let needed = torero::commands::PermissionMask::MANAGE_CHANNELS
                | torero::commands::PermissionMask::MANAGE_ROLES;
            if !bits.contains(torero::commands::PermissionMask::ADMINISTRATOR)
                && !bits.contains(needed)
            {
                return false;
            }
        }
        valid_prefix(&config.prefix)
    }

    pub async fn room_setup(
        &self,
        ctx: &Context,
        scope: &Scope,
        template: &Template,
        args: &[&str],
    ) -> sqlx::Result<Reply> {
        use torero::events::InteractionKind;
        match args {
            ["setup"] => Ok(self.room_setup_home(scope, template)),
            ["begin"] => {
                let setup = RoomSetup {
                    category: template.rooms.as_ref().map(|c| c.category.clone()),
                    staff: template.rooms.as_ref().map(|c| c.staff.clone()),
                    prefix: template.rooms.as_ref().map(|c| c.prefix.clone()),
                    archive_category: template
                        .rooms
                        .as_ref()
                        .and_then(|c| c.archive_category.clone()),
                    transcript: template.rooms.as_ref().is_some_and(|c| c.transcript),
                    revision: template.revision,
                };
                if !self
                    .pending
                    .offer(scope, ctx, Prompt::RoomSetup(setup))
                    .await
                {
                    return Ok(session::stale());
                }
                let nonce = ctx.interaction_id().as_str().to_owned();
                Ok(self.room_categories(scope, &nonce, 0))
            }
            ["cat", nonce, page] | ["role", nonce, page] => {
                let step = args[0];
                let Ok(page) = page.parse::<usize>() else {
                    return Ok(session::stale());
                };
                let picking = ctx.kind() == Some(InteractionKind::Menu);
                if picking {
                    let [value] = ctx.values() else {
                        return Ok(session::stale());
                    };
                    let Ok(id) = MatadorId::parse(value) else {
                        return Ok(session::stale());
                    };
                    let Some(setup) = self.pending.take(scope, nonce).await else {
                        return Ok(session::stale());
                    };
                    let Prompt::RoomSetup(mut picked) = setup else {
                        return Ok(session::stale());
                    };
                    if step == "cat" {
                        picked.category = Some(id);
                    } else {
                        picked.staff = Some(id);
                    }
                    let done = picked.clone();
                    if !self
                        .pending
                        .offer(scope, ctx, Prompt::RoomSetup(picked))
                        .await
                    {
                        return Ok(session::stale());
                    }
                    let next = ctx.interaction_id().as_str().to_owned();
                    if step == "cat" {
                        return Ok(self.room_roles(scope, &next, 0));
                    }
                    return Ok(self.room_summary(scope, &done, &next));
                }
                if ctx.kind() != Some(InteractionKind::Button) {
                    return Ok(session::stale());
                }
                // Pagination rebinds the nonce so a stale page cannot pick.
                let Some(setup) = self.pending.take(scope, nonce).await else {
                    return Ok(session::stale());
                };
                if !matches!(setup, Prompt::RoomSetup(_)) {
                    return Ok(session::stale());
                }
                if !self.pending.offer(scope, ctx, setup).await {
                    return Ok(session::stale());
                }
                let next = ctx.interaction_id().as_str().to_owned();
                Ok(if step == "cat" {
                    self.room_categories(scope, &next, page)
                } else {
                    self.room_roles(scope, &next, page)
                })
            }
            ["prefix", nonce] => {
                let Some(setup) = self.pending.take(scope, nonce).await else {
                    return Ok(session::stale());
                };
                if !matches!(setup, Prompt::RoomSetup(_)) {
                    return Ok(session::stale());
                }
                if !self.pending.offer(scope, ctx, setup).await {
                    return Ok(session::stale());
                }
                Ok(editor::form(
                    ctx,
                    tr("Channel prefix", "Prefisso dei canali"),
                    &[("prefix", slug_hint(), false)],
                ))
            }
            ["default", nonce] => {
                let Some(setup) = self.pending.take(scope, nonce).await else {
                    return Ok(session::stale());
                };
                let Prompt::RoomSetup(mut picked) = setup else {
                    return Ok(session::stale());
                };
                picked.prefix = Some("ticket".into());
                let done = picked.clone();
                if !self
                    .pending
                    .offer(scope, ctx, Prompt::RoomSetup(picked))
                    .await
                {
                    return Ok(session::stale());
                }
                Ok(self.room_summary(scope, &done, ctx.interaction_id().as_str()))
            }
            ["destination", nonce, page] => {
                let picking = ctx.kind() == Some(InteractionKind::Menu);
                let Ok(page) = page.parse::<usize>() else {
                    return Ok(session::stale());
                };
                if picking {
                    let [value] = ctx.values() else {
                        return Ok(session::stale());
                    };
                    let Ok(id) = MatadorId::parse(value) else {
                        return Ok(session::stale());
                    };
                    let Some(setup) = self.pending.take(scope, nonce).await else {
                        return Ok(session::stale());
                    };
                    let Prompt::RoomSetup(mut picked) = setup else {
                        return Ok(session::stale());
                    };
                    picked.archive_category = Some(id);
                    let done = picked.clone();
                    if !self
                        .pending
                        .offer(scope, ctx, Prompt::RoomSetup(picked))
                        .await
                    {
                        return Ok(session::stale());
                    }
                    return Ok(self.room_summary(scope, &done, ctx.interaction_id().as_str()));
                }
                if ctx.kind() != Some(InteractionKind::Button) {
                    return Ok(session::stale());
                }
                let Some(setup) = self.pending.take(scope, nonce).await else {
                    return Ok(session::stale());
                };
                if !matches!(setup, Prompt::RoomSetup(_)) {
                    return Ok(session::stale());
                }
                if !self.pending.offer(scope, ctx, setup).await {
                    return Ok(session::stale());
                }
                let next = ctx.interaction_id().as_str().to_owned();
                Ok(self.room_destination(scope, &next, page))
            }
            ["noarchive", nonce] | ["mode", nonce] => {
                let Some(setup) = self.pending.take(scope, nonce).await else {
                    return Ok(session::stale());
                };
                let Prompt::RoomSetup(mut picked) = setup else {
                    return Ok(session::stale());
                };
                if args[0] == "noarchive" {
                    picked.archive_category = None;
                } else {
                    picked.transcript = !picked.transcript;
                }
                let done = picked.clone();
                if !self
                    .pending
                    .offer(scope, ctx, Prompt::RoomSetup(picked))
                    .await
                {
                    return Ok(session::stale());
                }
                Ok(self.room_summary(scope, &done, ctx.interaction_id().as_str()))
            }
            ["disable"] => {
                if !self
                    .pending
                    .offer(scope, ctx, Prompt::RoomDisable(template.revision))
                    .await
                {
                    return Ok(session::stale());
                }
                let nonce = ctx.interaction_id();
                Ok(ui::private(
                    Card::new()
                        .title(tr("Disable ticket channels?", "Disattivare i canali ticket?"))
                        .text(tr(
                            "New requests return to the private desk. Existing channels keep working.",
                            "Le nuove richieste tornano ai messaggi privati del pannello. I canali esistenti continuano a funzionare.",
                        )),
                )
                .with_button(ui::button(
                    &format!("desk:confirm:{nonce}"),
                    tr("Disable", "Disattiva"),
                ))
                .with_button(ui::button(
                    &format!("desk:cancel:{nonce}"),
                    tr("Cancel", "Annulla"),
                )))
            }
            _ => Ok(session::stale()),
        }
    }

    fn room_setup_home(&self, scope: &Scope, template: &Template) -> Reply {
        let mut card = Card::new()
            .title(tr("Private channels", "Canali privati"))
            .text(explain());
        if let Some(config) = &template.rooms {
            let server = self.settings.admins.directory.server(&scope.server);
            let category = server
                .as_ref()
                .and_then(|s| s.channel_description(&config.category))
                .map(|d| session::display(&d.name))
                .unwrap_or_else(|| format!("ID {}", config.category.as_str()));
            let staff = server
                .as_ref()
                .and_then(|s| s.role_name(&config.staff))
                .map(session::display)
                .unwrap_or_else(|| format!("ID {}", config.staff.as_str()));
            card = card
                .field(
                    tr("Status", "Stato"),
                    tr("Active for new tickets", "Attivo per i nuovi ticket"),
                )
                .field(tr("Category", "Categoria"), category)
                .field(tr("Staff role", "Ruolo staff"), staff)
                .field(tr("Prefix", "Prefisso"), &config.prefix);
        } else {
            card = card.field(
                tr("Status", "Stato"),
                tr("Not configured", "Non configurato"),
            );
        }
        let mut reply = ui::private(card)
            .with_button(ui::primary(
                "desk:room:begin",
                if template.rooms.is_some() {
                    tr("Change setup", "Modifica configurazione")
                } else {
                    tr("Configure", "Configura")
                },
            ))
            .with_button(ui::button(
                "desk:settings",
                tr("Ticket settings", "Impostazioni ticket"),
            ));
        if template.rooms.is_some() {
            reply = reply.with_button(ui::button(
                "desk:room:disable",
                tr("Disable channels", "Disattiva canali"),
            ));
        }
        reply
    }

    fn category_items(&self, scope: &Scope) -> Vec<(MatadorId, String)> {
        let mut items = Vec::new();
        if let Some(server) = self.settings.admins.directory.server(&scope.server)
            && let Some(ids) = server.channel_ids()
        {
            for id in ids {
                if let Some(desc) = server.channel_description(id)
                    && desc.kind == "category"
                {
                    items.push((id.clone(), session::display(&desc.name)));
                }
            }
        }
        items
    }

    fn role_items(&self, scope: &Scope) -> Vec<(MatadorId, String)> {
        let mut items = Vec::new();
        if let Some(server) = self.settings.admins.directory.server(&scope.server)
            && let Some(roles) = server.roles()
        {
            for id in roles.keys() {
                if id.as_str() == scope.server.as_str() {
                    continue;
                }
                let label = server
                    .role_name(id)
                    .map(session::display)
                    .unwrap_or_else(|| format!("ID {}", id.as_str()));
                items.push((id.clone(), label));
            }
        }
        items
    }

    fn room_categories(&self, scope: &Scope, nonce: &str, page: usize) -> Reply {
        let items = self.category_items(scope);
        if items.is_empty() {
            return back(ui::note(
                tr("No categories found", "Nessuna categoria trovata"),
                tr(
                    "Create a Matador category first, then reopen this screen.",
                    "Crea prima una categoria Matador, poi riapri questa schermata.",
                ),
            ));
        }
        let reply = ui::note(
            tr("Ticket destination", "Destinazione dei ticket"),
            tr(
                "New ticket channels are created inside this category.",
                "I nuovi canali ticket vengono creati in questa categoria.",
            ),
        );
        picker::menu(
            reply,
            items,
            tr("Choose a category", "Scegli una categoria"),
            &format!("desk:room:cat:{nonce}"),
            page,
        )
    }

    fn room_destination(&self, scope: &Scope, nonce: &str, page: usize) -> Reply {
        let items = self.category_items(scope);
        if items.is_empty() {
            return back(ui::note(
                tr("No categories found", "Nessuna categoria trovata"),
                tr(
                    "Create a Matador category first, then reopen this screen.",
                    "Crea prima una categoria Matador, poi riapri questa schermata.",
                ),
            ));
        }
        let reply = ui::note(
            tr("Archive destination", "Destinazione dell'archivio"),
            tr(
                "Creates a private archive entry channel here. The original channel is not moved.",
                "Crea qui un canale archivio privato. Il canale originale non viene spostato.",
            ),
        );
        picker::menu(
            reply,
            items,
            tr(
                "Choose the archive category",
                "Scegli la categoria archivio",
            ),
            &format!("desk:room:destination:{nonce}"),
            page,
        )
    }

    fn room_roles(&self, scope: &Scope, nonce: &str, page: usize) -> Reply {
        let items = self.role_items(scope);
        if items.is_empty() {
            return back(ui::note(
                tr("No roles found", "Nessun ruolo trovato"),
                tr(
                    "Create a dedicated staff role first, then reopen this screen.",
                    "Crea prima un ruolo staff dedicato, poi riapri questa schermata.",
                ),
            ));
        }
        let reply = ui::note(
            tr("Staff role", "Ruolo staff"),
            tr(
                "Members with this role read every ticket channel, including archives. Do not reuse the verification or automatic roles.",
                "Chi ha questo ruolo legge ogni canale ticket, archivio incluso. Non riusare i ruoli di verifica o automatici.",
            ),
        );
        picker::menu(
            reply,
            items,
            tr("Choose the staff role", "Scegli il ruolo staff"),
            &format!("desk:room:role:{nonce}"),
            page,
        )
    }

    fn room_summary(&self, scope: &Scope, setup: &RoomSetup, nonce: &str) -> Reply {
        let server = self.settings.admins.directory.server(&scope.server);
        let named = |category: &MatadorId, staff: &MatadorId| {
            let category_name = server
                .as_ref()
                .and_then(|s| s.channel_description(category))
                .map(|d| session::display(&d.name))
                .unwrap_or_else(|| format!("ID {}", category.as_str()));
            let role_name = server
                .as_ref()
                .and_then(|s| s.role_name(staff))
                .map(session::display)
                .unwrap_or_else(|| format!("ID {}", staff.as_str()));
            (category_name, role_name)
        };
        let mut card = Card::new()
            .title(tr("Channel setup", "Configurazione dei canali"))
            .text(explain())
            .field(
                tr("Prefix", "Prefisso"),
                setup.prefix.clone().unwrap_or_else(|| "ticket".into()),
            );
        if let (Some(category), Some(staff)) = (&setup.category, &setup.staff) {
            let (category_name, role_name) = named(category, staff);
            card = card
                .field(tr("Category", "Categoria"), category_name)
                .field(tr("Staff role", "Ruolo staff"), role_name);
        }
        let archive_name = match &setup.archive_category {
            Some(id) => server
                .as_ref()
                .and_then(|s| s.channel_description(id))
                .map(|d| session::display(&d.name))
                .unwrap_or_else(|| format!("ID {}", id.as_str())),
            None => tr("None (kept in place)", "Nessuna (resta sul posto)").to_owned(),
        };
        card = card
            .field(tr("Archive entry", "Copia archivio"), archive_name)
            .field(
                tr("Transcripts", "Trascrizioni"),
                if setup.transcript {
                    tr("Text export enabled", "Esportazione testuale attiva")
                } else {
                    tr("Retain only", "Solo conservazione")
                },
            );
        let mut reply = ui::private(card);
        if setup.category.is_some() && setup.staff.is_some() {
            reply = reply.with_button(ui::primary(
                &format!("desk:confirm:{nonce}"),
                tr("Confirm setup", "Conferma configurazione"),
            ));
        } else {
            reply = reply.with_button(ui::primary(
                "desk:room:begin",
                tr("Start over", "Ricomincia"),
            ));
        }
        reply = reply
            .with_button(ui::button(
                &format!("desk:room:prefix:{nonce}"),
                tr("Edit prefix", "Modifica prefisso"),
            ))
            .with_button(ui::button(
                &format!("desk:room:default:{nonce}"),
                tr("Use ticket", "Usa ticket"),
            ))
            .with_button(ui::button(
                &format!("desk:room:destination:{nonce}:0"),
                tr("Archive destination", "Destinazione archivio"),
            ))
            .with_button(ui::button(
                &format!("desk:room:mode:{nonce}"),
                if setup.transcript {
                    tr("Retain only", "Solo conservazione")
                } else {
                    tr("Enable text export", "Attiva esportazione testuale")
                },
            ))
            .with_button(ui::button(
                &format!("desk:cancel:{nonce}"),
                tr("Cancel", "Annulla"),
            ));
        if setup.archive_category.is_some() {
            reply = reply.with_button(ui::button(
                &format!("desk:room:noarchive:{nonce}"),
                tr("No archive entry", "Nessuna copia archivio"),
            ));
        }
        reply
    }

    /// Persist a confirmed configuration after revalidating every selection
    /// against the live directory, role exclusivity and template revision.
    pub async fn save_room_setup(&self, scope: &Scope, setup: RoomSetup) -> sqlx::Result<Reply> {
        if !scope.admin {
            return Ok(session::denied());
        }
        let mut template = self.tickets.template(scope).await?;
        if template.revision != setup.revision {
            return Ok(session::stale());
        }
        let (Some(category), Some(staff)) = (setup.category, setup.staff) else {
            return Ok(session::stale());
        };
        let config = RoomConfig {
            category,
            staff,
            prefix: setup.prefix.unwrap_or_else(|| "ticket".into()),
            archive_category: setup.archive_category.clone(),
            transcript: setup.transcript,
        };
        if let Some(archive) = &config.archive_category {
            let valid = match self.settings.admins.directory.server(&scope.server) {
                Some(server) => server
                    .channel_description(archive)
                    .is_some_and(|desc| desc.kind == "category"),
                None => false,
            };
            if !valid {
                return Ok(back(ui::note(
                    tr(
                        "Check the channel setup",
                        "Controlla la configurazione dei canali",
                    ),
                    tr(
                        "The archive destination must be a real category.",
                        "La destinazione dell'archivio deve essere una categoria reale.",
                    ),
                )));
            }
        }
        if !self.valid_room_config(scope, &config).await {
            return Ok(back(ui::note(
                tr(
                    "Check the channel setup",
                    "Controlla la configurazione dei canali",
                ),
                tr(
                    "Use a real category and a dedicated staff role, not the verification or automatic roles. The bot needs Manage channels and Manage roles, or Administrator.",
                    "Usa una categoria reale e un ruolo staff dedicato, non i ruoli di verifica o automatici. Il bot richiede Gestione canali e Gestione ruoli, oppure Amministratore.",
                ),
            )));
        }
        template.rooms = Some(config);
        if !self.tickets.save_template(scope, &mut template).await? {
            return Ok(session::stale());
        }
        Ok(back(ui::note(
            tr("Ticket channels active", "Canali ticket attivi"),
            tr(
                "New tickets open a private channel. Existing desk conversations are unchanged.",
                "I nuovi ticket aprono un canale privato. Le conversazioni esistenti non cambiano.",
            ),
        )))
    }

    /// Prefix form submission: validate the slug, keep the pending setup and
    /// return to the summary with a freshly bound confirmation.
    pub async fn room_prefix_input(
        &self,
        ctx: &Context,
        scope: &Scope,
        mut setup: RoomSetup,
    ) -> sqlx::Result<Reply> {
        let valid = session::input(ctx, "prefix", 16)
            .filter(|p| valid_prefix(p))
            .map(str::to_owned);
        let Some(prefix) = valid else {
            return Ok(ui::note(
                tr("Invalid prefix", "Prefisso non valido"),
                slug_hint(),
            ));
        };
        setup.prefix = Some(prefix);
        if !self
            .pending
            .offer(scope, ctx, Prompt::RoomSetup(setup.clone()))
            .await
        {
            return Ok(session::stale());
        }
        Ok(self.room_summary(scope, &setup, ctx.interaction_id().as_str()))
    }

    pub async fn disable_rooms(&self, scope: &Scope, revision: i64) -> sqlx::Result<Reply> {
        if !scope.admin {
            return Ok(session::denied());
        }
        let mut template = self.tickets.template(scope).await?;
        if template.revision != revision {
            return Ok(session::stale());
        }
        template.rooms = None;
        if !self.tickets.save_template(scope, &mut template).await? {
            return Ok(session::stale());
        }
        Ok(back(ui::note(
            tr("Ticket channels disabled", "Canali ticket disattivati"),
            tr(
                "New requests return to the panel's private messages. Existing channels keep working.",
                "Le nuove richieste tornano ai messaggi privati del pannello. I canali esistenti continuano a funzionare.",
            ),
        )))
    }
}

fn back(reply: Reply) -> Reply {
    reply.with_button(ui::button(
        "desk:room:setup",
        tr("Private channels", "Canali privati"),
    ))
}
