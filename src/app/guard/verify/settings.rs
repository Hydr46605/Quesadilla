use super::*;
use crate::app::greetings::SETUP;
use crate::app::tickets;

impl Guard {
    pub(super) async fn review_role(
        &self,
        ctx: &Context,
        scope: &Scope,
        mut policy: Policy,
        server: &ServerSnapshot,
        role: MatadorId,
    ) -> Result<Reply> {
        policy.owner = scope.person.to_string();
        policy.name = server.role_name(&role).unwrap_or_default().to_owned();
        policy.role = Some(role.clone());
        if let Some(reason) = self.role_rejection(scope, server, &role).await? {
            let name = session::display(server.role_name(&role).unwrap_or(role.as_str()));
            let reply = ui::private(
                Card::new()
                    .title(tr("Role unavailable", "Ruolo non utilizzabile"))
                    .text(format!("{name}: {reason}"))
                    .footer(instructions()),
            )
            .with_button(ui::button("verify:guide", access::title()))
            .with_button(ui::button(
                "utility-bot",
                tr("Bot permissions", "Permessi del bot"),
            ))
            .with_button(ui::button("verify:settings", tr("Back", "Indietro")));
            return Ok(self.settings.navigation.private_page(ctx, reply));
        }
        let Some(access) = Access::inspect(server, &role) else {
            return Ok(session::stale());
        };
        policy.access = access;
        if !self.valid_role(scope, &policy).await? {
            return Ok(session::stale());
        }
        Ok(self.review_rules(ctx, scope, policy, 0).await)
    }

    /// The first reason a role cannot verify members, or None when it can.
    /// Shared by the review screen and the blocked-role diagnostic picker.
    async fn role_rejection(
        &self,
        scope: &Scope,
        server: &ServerSnapshot,
        role: &MatadorId,
    ) -> Result<Option<String>> {
        if role.as_str() == scope.server.as_str() {
            return Ok(Some(
                tr("This is the everyone role.", "Questo è il ruolo everyone.").into(),
            ));
        }
        if roles::offered(&self.pool, &scope.server, role).await? {
            return Ok(Some(tr(
                "Automatic or optional assignment: members would keep or gain access without verification.",
                "Assegnazione automatica o facoltativa: i membri avrebbero accesso senza verifica.",
            ).into()));
        }
        if tickets::staff_role_reserved(&self.pool, &scope.server, role).await? {
            return Ok(Some(
                tr(
                    "This role serves ticket channels. Verification must not assign it.",
                    "Questo ruolo serve i canali ticket. La verifica non deve assegnarlo.",
                )
                .into(),
            ));
        }
        if Graph::load(&self.pool, &scope.server)
            .await?
            .protected(role)
        {
            return Ok(Some(
                tr(
                    "This role is protected in the permission graph.",
                    "Questo ruolo è protetto nel grafo dei permessi.",
                )
                .into(),
            ));
        }
        let Some(bot) = self.settings.admins.directory.bot_id() else {
            return Ok(Some(
                tr(
                    "Bot identity unavailable.",
                    "Identità del bot non disponibile.",
                )
                .into(),
            ));
        };
        if server
            .member_roles(&bot)
            .is_some_and(|held| held.contains(role))
        {
            return Ok(Some(
                tr("This is my own role.", "Questo è il mio ruolo.").into(),
            ));
        }
        if server
            .listed_role_bits(&bot)
            .is_some_and(|p| !p.contains(Mask::MANAGE_ROLES) && !p.contains(Mask::ADMINISTRATOR))
        {
            return Ok(Some(
                tr(
                    "I need Manage roles to assign it.",
                    "Mi serve Gestione ruoli per assegnarlo.",
                )
                .into(),
            ));
        }
        if let Some(issue) = Access::diagnose(server, role) {
            return Ok(Some(issue));
        }
        if !Guard::eligible_role(scope, server, &bot, role) {
            return Ok(Some(
                tr(
                    "The role is not below mine or its data is missing.",
                    "Il ruolo non è sotto il mio o i suoi dati mancano.",
                )
                .into(),
            ));
        }
        Ok(None)
    }

    pub(super) async fn verify_settings(
        &self,
        ctx: &Context,
        scope: &Scope,
        policy: Policy,
        arg: &str,
    ) -> Result<Reply> {
        let Some(server) = self.snapshot(scope) else {
            return Ok(session::stale());
        };
        let (kind, page) = if let Some((kind, params)) = arg.split_once(':') {
            let Some((rev, page)) = params.split_once(':') else {
                return Ok(session::stale());
            };
            let Ok(page) = page.parse::<u16>() else {
                return Ok(session::stale());
            };
            if rev.parse() != Ok(policy.revision) {
                return Ok(session::stale());
            }
            (kind, page as usize)
        } else {
            (arg, 0)
        };
        let valid = self.valid_role(scope, &policy).await?;
        if kind == "review" && ctx.kind() == Some(InteractionKind::Button) {
            let Some(role) = policy.role.clone() else {
                return Ok(session::stale());
            };
            return self.review_role(ctx, scope, policy, &server, role).await;
        }
        if ctx.kind() == Some(InteractionKind::Menu) {
            let [value] = ctx.values() else {
                return Ok(session::stale());
            };
            let Ok(id) = MatadorId::parse(value) else {
                return Ok(session::stale());
            };
            if matches!(kind, "role" | "blocked") {
                if valid && kind == "role" && policy.role.as_ref() == Some(&id) {
                    return Ok(ui::note(
                        tr("Verification role", "Ruolo di verifica"),
                        session::display(&policy.name).as_str(),
                    )
                    .with_button(ui::button("verify:settings", tr("Back", "Indietro"))));
                }
                return self.review_role(ctx, scope, policy, &server, id).await;
            }
            if kind != "channel" || !valid {
                return Ok(session::stale());
            }
            let Some(name) = server.text_channels().get(&id) else {
                return Ok(session::stale());
            };
            if !access::entry_channel(&server, scope, &id) {
                return Ok(access::blocked_entry());
            }
            let reply = ui::private(self.panel_card(scope, &policy)).with_content(format!(
                "{} · #{} · {id}",
                tr("Publish", "Pubblica"),
                session::display(name)
            ));
            let change = Change {
                policy,
                publish: Some(Destination::Channel(id, name.clone())),
            };
            let reply = self.review(ctx, scope, Review::Verify(change), reply).await;
            return Ok(self.settings.navigation.private_page(ctx, reply));
        }
        let role_title = tr("Verification role", "Ruolo di verifica");
        let channel_title = tr("Panel channel", "Canale del pannello");
        let mut card = Card::new().title(if kind == "saved" {
            tr("Saved", "Salvato")
        } else {
            tr("Verification", "Verifica")
        });
        let mut roles = Vec::new();
        let mut blocked = Vec::new();
        if let Some(bot) = self.settings.admins.directory.bot_id()
            && let Some(list) = server.roles()
        {
            let offered = roles::offered_roles(&self.pool, &scope.server).await?;
            let reserved = tickets::staff_roles_reserved(&self.pool, &scope.server).await?;
            let graph = Graph::load(&self.pool, &scope.server).await?;
            for role in list.keys() {
                if role.as_str() == scope.server.as_str() {
                    continue;
                }
                let name = session::display(server.role_name(role).unwrap_or_default());
                let excluded = offered.contains(role)
                    || reserved.contains(role.as_str())
                    || graph.protected(role)
                    || server
                        .member_roles(&bot)
                        .is_some_and(|held| held.contains(role))
                    || !Self::eligible_role(scope, &server, &bot, role)
                    || Access::inspect(&server, role).is_none();
                if excluded {
                    blocked.push((role.clone(), name));
                } else {
                    roles.push((role.clone(), name));
                }
            }
        }
        if valid {
            let channel = sqlx::query_scalar::<_, Option<String>>(
                "SELECT panel_channel FROM verification_roles WHERE server_id=$1 AND revision=$2",
            )
            .bind(scope.server.as_str())
            .bind(policy.revision)
            .fetch_optional(&self.pool)
            .await?
            .flatten()
            .and_then(|id| MatadorId::parse(&id).ok())
            .and_then(|id| {
                server
                    .text_channels()
                    .get(&id)
                    .map(|s| format!("#{}", session::display(s)))
            });
            card = card
                .text(tr(
                    "Choose a channel to preview the panel before publishing.",
                    "Scegli un canale per vedere l'anteprima prima di pubblicare.",
                ))
                .field(role_title, session::display(&policy.name))
                .field(
                    channel_title,
                    channel
                        .as_deref()
                        .unwrap_or(tr("Not published", "Non pubblicato")),
                )
                .field(access::title(), policy.access.summary());
        } else {
            card = card.text(if policy.role.is_some() {
                tr(
                    "Verification paused. Check the role and channel rules, select the role again and publish a new panel.",
                    "Verifica in pausa. Controlla il ruolo e le regole dei canali, riseleziona il ruolo e pubblica un nuovo pannello.",
                )
            } else {
                instructions()
            });
            if roles.is_empty() {
                card = card.footer(tr(
                    "No eligible roles. Check Manage roles and role order.",
                    "Nessun ruolo idoneo. Controlla Gestione ruoli e la gerarchia.",
                ));
            }
        }
        let mut reply = ui::private(
            ui::illustrated(card, self.settings.guard_art.as_deref())
                .expect("validated guard picture"),
        );
        let rev = policy.revision;
        if valid {
            let mut channels = picker::channels(&server);
            channels.retain(|(id, _)| access::entry_channel(&server, scope, id));
            if channels.is_empty() {
                reply = reply.with_content(access::entry_hint());
            }
            reply = picker::menu(
                reply,
                channels,
                channel_title,
                &format!("verify:channel:{rev}"),
                if kind == "channel" { page } else { 0 },
            );
        }
        reply = picker::menu(
            reply,
            roles,
            role_title,
            &format!("verify:role:{rev}"),
            if kind == "role" { page } else { 0 },
        );
        if !blocked.is_empty() {
            reply = picker::menu(
                reply,
                blocked,
                tr("Why is a role missing?", "Perché manca un ruolo?"),
                &format!("verify:blocked:{rev}"),
                if kind == "blocked" { page } else { 0 },
            );
        }
        if !valid
            && let Some(role) = &policy.role
            && server.role_name(role) == Some(policy.name.as_str())
            && self.role_rejection(scope, &server, role).await?.is_none()
        {
            reply = reply.with_button(ui::primary(
                &format!("verify:review:{rev}:0"),
                tr("Review changes", "Rivedi modifiche"),
            ));
        }
        if policy.role.is_some() {
            reply = reply.with_button(ui::button(
                "verify:disable",
                tr("Disable verification", "Disattiva verifica"),
            ));
        }
        reply = reply
            .with_button(ui::button("verify:guide", access::title()))
            .with_button(ui::button(
                "utility-bot",
                tr("Bot permissions", "Permessi del bot"),
            ))
            .with_button(ui::button(
                SETUP,
                tr("Back to setup", "Torna alla configurazione"),
            ));
        Ok(self.settings.navigation.private_page(ctx, reply))
    }

    pub(super) async fn publish_panel(
        &self,
        ctx: &Context,
        scope: &Scope,
        policy: &Policy,
        channel: MatadorId,
        name: &str,
    ) -> Result<Reply> {
        let event = ctx.interaction_id().as_str();
        if self.snapshot(scope).is_none_or(|s| {
            !access::entry_channel(&s, scope, &channel)
                || s.text_channels().get(&channel).is_none_or(|n| n != name)
        }) || !audit::reserve(
            &self.pool,
            scope,
            event,
            "verify.publish",
            channel.as_str(),
            "",
        )
        .await?
        {
            return Ok(session::stale());
        }
        let [begin, help] = Self::controls(policy);
        let payload = MessagePayload::default()
            .without_previews()
            .with_card(self.panel_card(scope, policy))
            .with_button(begin)
            .with_button(help);
        let status = timeout(
            Duration::from_secs(2),
            self.client.send_message(&channel, &payload),
        )
        .await
        .map_or("unknown", audit::outcome);
        audit::finish(&self.pool, &scope.server, event, channel.as_str(), status).await?;
        if status == "ok" {
            sqlx::query(
                "UPDATE verification_roles SET panel_channel=$1 WHERE server_id=$2 AND revision=$3",
            )
            .bind(channel.as_str())
            .bind(scope.server.as_str())
            .bind(policy.revision)
            .execute(&self.pool)
            .await?;
        }
        Ok(ui::note(
            audit::label(status),
            &format!(
                "#{} · {}",
                session::display(name),
                session::display(&policy.name)
            ),
        )
        .with_button(ui::button(
            "verify:settings",
            tr("Verification", "Verifica"),
        ))
        .with_button(ui::button(
            SETUP,
            tr("Back to setup", "Torna alla configurazione"),
        )))
    }
}
