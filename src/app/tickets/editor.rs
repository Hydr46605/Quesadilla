use sqlx::Result;
use torero::commands::PermissionMask;
use torero::components::{Card, CardColor, Form, FormField};
use torero::ids::MatadorId;
use torero::{Context, Reply};

use super::template::{MAX_TOPICS, Template, Topic, single};
use super::{Desk, Prompt, Scope, session};
use crate::app::language::tr;
use crate::app::ui;
use crate::config::artwork;

pub(super) enum Edit {
    Copy,
    Picture,
    Color,
    Footer,
    Topic(usize),
    Agent,
    Access(String, bool),
    Publish(Reply),
}

pub(super) fn form(ctx: &Context, title: &str, items: &[(&str, &str, bool)]) -> Reply {
    let fields = items
        .iter()
        .map(|(key, label, long)| {
            FormField::new(ui::component(key), *label, *long).expect("ticket field")
        })
        .collect();
    let id = ui::component(&format!("desk:submit:{}", ctx.interaction_id()));
    Reply::default().with_form(Form::new(id, title, fields).expect("ticket form"))
}

fn back(reply: Reply) -> Reply {
    reply.with_button(ui::button(
        "desk:settings",
        tr("Ticket settings", "Impostazioni ticket"),
    ))
}

fn configure(template: &Template, picture: Option<&str>) -> Reply {
    let mut card = Card::new()
        .title(tr("Ticket categories", "Categorie dei ticket"))
        .text(tr(
            "Choose a category to edit its button, description and question.",
            "Scegli una categoria per modificare pulsante, descrizione e domanda.",
        ));
    let topics = template.topics();
    let mut reply = Reply::default().private().without_previews();
    for (slot, t) in topics.iter().enumerate() {
        let state = if t.active {
            tr("Visible", "Visibile")
        } else {
            tr("Hidden", "Nascosta")
        };
        card = card.field(format!("{} · {state}", t.label), &t.hint);
        reply = reply.with_button(ui::button(&format!("desk:edit:topic:{slot}"), &t.label));
    }
    if topics.len() < MAX_TOPICS {
        reply = reply.with_button(ui::primary(
            &format!("desk:edit:write:{}", topics.len()),
            tr("Add category", "Aggiungi categoria"),
        ));
    }
    let card = ui::illustrated(card, picture).expect("validated ticket picture");
    back(reply.with_card(card))
}

fn agents(template: &Template, picture: Option<&str>) -> Reply {
    let mut card=Card::new().title(tr("Ticket operators","Operatori dei ticket"))
        .text(tr("Operators can read all tickets and internal notes, but cannot change server settings. Admins always have access.",
        "Gli operatori leggono tutti i ticket e le note interne, ma non possono configurare il server. Gli amministratori hanno già accesso."));
    let mut reply = Reply::default().private().without_previews();
    for (i, person) in template.agents.iter().enumerate() {
        card = card.field(format!("{}. ID", i + 1), person);
        reply = reply.with_button(ui::button(
            &format!("desk:edit:remove:{person}"),
            &format!("{} {}", tr("Remove", "Rimuovi"), i + 1),
        ));
    }
    if template.agents.len() < 12 {
        reply = reply.with_button(ui::primary(
            "desk:edit:agent",
            tr("Add operator", "Aggiungi operatore"),
        ));
    }
    let card = ui::illustrated(card, picture).expect("validated ticket picture");
    back(reply.with_card(card))
}

impl Desk {
    fn publish_here(&self, scope: &Scope, ctx: &Context) -> Option<String> {
        let p = ctx.ids().permissions?;
        if !p.contains(PermissionMask::ADMINISTRATOR)
            && !p.contains(PermissionMask::SEND_MESSAGES | PermissionMask::MANAGE_MESSAGES)
        {
            return None;
        }
        let server = self.settings.admins.directory.server(&scope.server)?;
        server
            .text_channels()
            .get(&scope.channel)
            .map(|name| session::display(name))
    }

    async fn edit_prompt(
        &self,
        ctx: &Context,
        scope: &Scope,
        rev: i64,
        action: Edit,
        reply: Reply,
    ) -> Reply {
        if self
            .pending
            .offer(scope, ctx, Prompt::Edit(rev, action))
            .await
        {
            reply
        } else {
            session::stale()
        }
    }

    async fn review_agent(
        &self,
        ctx: &Context,
        scope: &Scope,
        rev: i64,
        id: &str,
        add: bool,
    ) -> Reply {
        let Ok(person) = MatadorId::parse(id) else {
            return session::stale();
        };
        let name = self
            .settings
            .admins
            .directory
            .server(&scope.server)
            .and_then(|s| s.username(&person).map(session::display));
        if add && (person == scope.person || name.is_none() || id.starts_with('0')) {
            return back(ui::note(
                tr("Check the member ID", "Controlla l'ID"),
                tr(
                    "Choose another member I can identify in this server.",
                    "Scegli un altro membro che posso identificare in questo server.",
                ),
            ));
        }
        let action = if add {
            tr("Grant access", "Concedi accesso")
        } else {
            tr("Revoke access", "Revoca accesso")
        };
        let text = if add {
            tr(
                "This person will see every ticket and internal note, including the archive.",
                "Potrà leggere tutti i ticket e le note interne, anche in archivio.",
            )
        } else {
            tr(
                "Open assignments will return to the queue. Administrators keep their own access.",
                "I ticket aperti torneranno in coda. Gli amministratori mantengono il proprio accesso.",
            )
        };
        let card = Card::new()
            .title(action)
            .text(text)
            .field(name.as_deref().unwrap_or("ID"), id);
        let reply = ui::private(card)
            .with_button(ui::primary(
                &format!("desk:edit:confirm:{}", ctx.interaction_id()),
                action,
            ))
            .with_button(ui::button(
                &format!("desk:edit:cancel:{}", ctx.interaction_id()),
                tr("Cancel", "Annulla"),
            ));
        self.edit_prompt(ctx, scope, rev, Edit::Access(id.to_owned(), add), reply)
            .await
    }

    pub async fn editor(
        &self,
        ctx: &Context,
        scope: &Scope,
        mut template: Template,
        args: &[&str],
    ) -> Result<Reply> {
        let rev = template.revision;
        let topics = template.topics();
        let reply = match args {
            ["categories"] => configure(&template, self.settings.ticket_desk_scene()),
            ["layout", version] if version.parse::<i64>().ok() == Some(rev) => {
                template.compact = !template.compact;
                if !self.tickets.save_template(scope, &mut template).await? {
                    return Ok(session::stale());
                }
                self.settings_view(scope).await?
            }
            ["team"] => agents(&template, self.settings.ticket_desk_scene()),
            ["cancel", nonce] => {
                self.pending.take(scope, nonce).await;
                agents(&template, self.settings.ticket_desk_scene())
            }
            ["remove", person] if template.agents.iter().any(|a| a == person) => {
                self.review_agent(ctx, scope, rev, person, false).await
            }
            ["topic", slot] => {
                let Ok(i) = slot.parse::<usize>() else {
                    return Ok(session::stale());
                };
                let Some(t) = topics.get(i) else {
                    return Ok(session::stale());
                };
                let mut reply = ui::private(
                    Card::new()
                        .title(&t.label)
                        .text(&t.hint)
                        .field(tr("Question", "Domanda"), &t.question),
                )
                .with_button(ui::button(
                    &format!("desk:edit:write:{i}"),
                    tr("Edit", "Modifica"),
                ));
                if !t.active || topics.iter().filter(|t| t.active).count() > 1 {
                    reply = reply.with_button(ui::button(
                        &format!("desk:edit:toggle:{i}:{rev}"),
                        if t.active {
                            tr("Hide", "Nascondi")
                        } else {
                            tr("Show", "Mostra")
                        },
                    ));
                }
                reply.with_button(ui::button(
                    "desk:edit:categories",
                    tr("Categories", "Categorie"),
                ))
            }
            ["toggle", slot, version] if version.parse::<i64>().ok() == Some(rev) => {
                let Ok(i) = slot.parse::<usize>() else {
                    return Ok(session::stale());
                };
                let Some(mut topic) = topics.get(i).cloned() else {
                    return Ok(session::stale());
                };
                if topic.active && topics.iter().filter(|t| t.active).count() == 1 {
                    return Ok(session::stale());
                }
                topic.active = !topic.active;
                template.slots[i] = Some(topic);
                if !self.tickets.save_template(scope, &mut template).await? {
                    return Ok(session::stale());
                }
                configure(&template, self.settings.ticket_desk_scene())
            }
            ["preview"] => {
                let panel = self.panel(scope, &template);
                let preview = panel.clone().private();
                if !self.tickets.policy(scope).await?.0 {
                    return Ok(back(
                        preview.with_card(
                            Card::new()
                                .title(tr("Preview only", "Solo anteprima"))
                                .text(tr(
                                    "Resume requests before publishing.",
                                    "Riattiva le richieste prima di pubblicare.",
                                )),
                        ),
                    ));
                }
                let Some(channel) = self.publish_here(scope, ctx) else {
                    return Ok(back(preview.with_card(Card::new().title(tr("Preview only","Solo anteprima")).text(tr(
                        "To publish, open settings where you can send and manage messages.",
                        "Per pubblicare, apri le impostazioni in un canale dove puoi inviare e gestire i messaggi."
                    )))));
                };
                let card = Card::new()
                    .title(format!("{} #{channel}", tr("Preview for", "Anteprima per")))
                    .text(tr(
                        "This will post a new panel. Existing posts stay unchanged.",
                        "Pubblicherai un nuovo pannello. Quelli precedenti resteranno invariati.",
                    ));
                let reply = back(preview.with_card(card).with_button(ui::primary(
                    &format!("desk:edit:confirm:{}", ctx.interaction_id()),
                    tr("Publish here", "Pubblica qui"),
                )));
                self.edit_prompt(ctx, scope, rev, Edit::Publish(panel), reply)
                    .await
            }
            ["confirm", nonce] => {
                let Some(Prompt::Edit(version, action)) = self.pending.take(scope, nonce).await
                else {
                    return Ok(session::stale());
                };
                if version != rev {
                    return Ok(session::stale());
                }
                match action {
                    Edit::Publish(panel)
                        if self.publish_here(scope, ctx).is_some()
                            && panel == self.panel(scope, &template)
                            && self.tickets.policy(scope).await?.0 =>
                    {
                        panel
                    }
                    Edit::Access(id, add) => {
                        if add {
                            let known = MatadorId::parse(&id).ok().is_some_and(|user| {
                                self.settings
                                    .admins
                                    .directory
                                    .server(&scope.server)
                                    .is_some_and(|s| s.username(&user).is_some())
                            });
                            if !known
                                || template.agents.len() >= 12
                                || template.agents.contains(&id)
                            {
                                return Ok(session::stale());
                            }
                            template.agents.push(id.clone());
                        } else {
                            template.agents.retain(|p| p != &id);
                        }
                        if !self
                            .tickets
                            .persist(scope, &template, (!add).then_some(id.as_str()))
                            .await?
                        {
                            return Ok(session::stale());
                        }
                        agents(&template, self.settings.ticket_desk_scene())
                    }
                    _ => session::stale(),
                }
            }
            _ => {
                let (action, reply) = match args {
                    ["agent"] => (
                        Edit::Agent,
                        form(
                            ctx,
                            tr("Add operator", "Aggiungi operatore"),
                            &[("person", tr("Member ID", "ID membro"), false)],
                        ),
                    ),
                    ["copy"] => (
                        Edit::Copy,
                        form(
                            ctx,
                            tr("Public panel", "Pannello pubblico"),
                            &[
                                ("title", tr("Title (60)", "Titolo (60)"), false),
                                ("text", tr("Introduction (350)", "Introduzione (350)"), true),
                            ],
                        ),
                    ),
                    ["picture"] => (
                        Edit::Picture,
                        form(
                            ctx,
                            tr("Panel artwork", "Immagine del pannello"),
                            &[(
                                "picture",
                                tr(
                                    "Media key, link, default or none",
                                    "Chiave, link, default o nessuna",
                                ),
                                false,
                            )],
                        ),
                    ),
                    ["color"] => (
                        Edit::Color,
                        form(
                            ctx,
                            tr("Card color", "Colore della scheda"),
                            &[(
                                "value",
                                tr(
                                    "Hex color #RRGGBB or none",
                                    "Colore esadecimale #RRGGBB oppure none",
                                ),
                                false,
                            )],
                        ),
                    ),
                    ["footer"] => (
                        Edit::Footer,
                        form(
                            ctx,
                            tr("Panel footer", "Piè di pagina del pannello"),
                            &[(
                                "footer",
                                tr(
                                    "Footer text (120) or default",
                                    "Testo piè di pagina (120) o default",
                                ),
                                false,
                            )],
                        ),
                    ),
                    ["write", slot] => {
                        let Ok(i) = slot.parse::<usize>() else {
                            return Ok(session::stale());
                        };
                        if i > topics.len() || i >= MAX_TOPICS {
                            return Ok(session::stale());
                        }
                        (
                            Edit::Topic(i),
                            form(
                                ctx,
                                tr("Category", "Categoria"),
                                &[
                                    ("label", tr("Button (24)", "Pulsante (24)"), false),
                                    ("hint", tr("Description (100)", "Descrizione (100)"), false),
                                    (
                                        "question",
                                        tr(
                                            "Question for the member (44)",
                                            "Domanda per il membro (44)",
                                        ),
                                        false,
                                    ),
                                ],
                            ),
                        )
                    }
                    _ => return Ok(session::stale()),
                };
                self.edit_prompt(ctx, scope, rev, action, reply).await
            }
        };
        Ok(reply)
    }

    pub async fn save_edit(
        &self,
        ctx: &Context,
        scope: &Scope,
        rev: i64,
        action: Edit,
    ) -> Result<Reply> {
        if !self.settings.admins.permits(ctx.ids()) {
            return Ok(session::denied());
        }
        let mut template = self.tickets.template(scope).await?;
        if template.revision != rev {
            return Ok(session::stale());
        }
        let invalid = || {
            back(ui::note(
                tr("Check the fields", "Controlla i campi"),
                tr(
                    "Use distinct labels, respect the length limits and avoid mentions.",
                    "Usa nomi diversi, rispetta i limiti indicati ed evita le menzioni.",
                ),
            ))
        };
        match action {
            Edit::Copy => {
                let (Some(title), Some(text)) = (
                    single(ctx, "title", 60),
                    session::input(ctx, "text", 350).filter(|t| !t.contains(['@', '<', '>'])),
                ) else {
                    return Ok(invalid());
                };
                template.title = Some(title.into());
                template.text = Some(text.into());
            }
            Edit::Picture => {
                template.picture = match single(ctx, "picture", 300) {
                    Some(raw) if ui::is_default_keyword(raw) => None,
                    Some(raw) if ui::is_none_keyword(raw) => Some("none".into()),
                    Some(raw) if artwork::media_key(raw).is_some() => artwork::media_key(raw),
                    _ => {
                        return Ok(back(ui::note(
                            tr("Invalid image", "Immagine non valida"),
                            ui::invalid_image(),
                        )));
                    }
                };
            }
            Edit::Color => {
                let raw = ctx.text_option("value").unwrap_or_default().trim();
                if raw.is_empty() {
                    return Ok(back(ui::note(
                        tr("Check the color", "Controlla il colore"),
                        tr(
                            "Use a hex color such as #8a7cff or none.",
                            "Usa un colore esadecimale come #8a7cff oppure none.",
                        ),
                    )));
                }
                template.color = if ui::is_none_keyword(raw) {
                    None
                } else if CardColor::parse(raw).is_ok() {
                    Some(raw.to_ascii_lowercase())
                } else {
                    return Ok(back(ui::note(
                        tr("Check the color", "Controlla il colore"),
                        tr(
                            "Use a hex color such as #8a7cff or none.",
                            "Usa un colore esadecimale come #8a7cff oppure none.",
                        ),
                    )));
                };
            }
            Edit::Footer => {
                template.footer = match single(ctx, "footer", 120) {
                    Some(raw) if ui::is_default_keyword(raw) => None,
                    Some(raw) => Some(raw.into()),
                    None => return Ok(invalid()),
                };
            }
            Edit::Topic(i) => {
                let Some(mut topic) = Topic::input(ctx) else {
                    return Ok(invalid());
                };
                let current = template.topics();
                if current
                    .iter()
                    .enumerate()
                    .any(|(n, t)| n != i && t.label.to_lowercase() == topic.label.to_lowercase())
                {
                    return Ok(invalid());
                }
                topic.active = current.get(i).is_none_or(|t| t.active);
                template.slots[i] = Some(topic);
            }
            Edit::Agent => {
                return Ok(self
                    .review_agent(
                        ctx,
                        scope,
                        rev,
                        single(ctx, "person", 20).unwrap_or_default(),
                        true,
                    )
                    .await);
            }
            _ => return Ok(session::stale()),
        }
        if !self.tickets.save_template(scope, &mut template).await? {
            return Ok(session::stale());
        }
        self.settings_view(scope).await
    }
}
