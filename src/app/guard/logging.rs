use torero::components::Card;

use super::*;
use crate::app::greetings::SETUP;
use crate::app::logbook::{self, Event};

pub(super) struct Route {
    channel: MatadorId,
    name: String,
    revision: i64,
    selected: i64,
}

fn labels(bits: i64) -> String {
    if bits == 0 {
        return tr("Off", "Disattivato").into();
    }
    Event::ALL
        .into_iter()
        .filter(|event| bits & event.bit() != 0)
        .map(Event::label)
        .collect::<Vec<_>>()
        .join(", ")
}

fn title() -> &'static str {
    tr("Log channels", "Canali di log")
}

impl Guard {
    pub(super) async fn logging(&self, ctx: &Context, scope: &Scope, arg: &str) -> Result<Reply> {
        if !self.owner(ctx, scope) {
            return Ok(session::denied());
        }
        let Some(server) = self.snapshot(scope) else {
            return Ok(session::stale());
        };
        let route = match (ctx.kind(), ctx.values(), arg.split_once(':')) {
            (Some(InteractionKind::Button), [], None) => {
                let Ok(page) = arg.parse::<u16>() else {
                    return Ok(session::stale());
                };
                return self.log_channels(ctx, scope, &server, page as usize).await;
            }
            (Some(InteractionKind::Menu), [id], None) if arg.parse::<u16>().is_ok() => {
                let Ok(channel) = MatadorId::parse(id) else {
                    return Ok(session::stale());
                };
                let Some(name) = server.text_channels().get(&channel) else {
                    return Ok(session::stale());
                };
                let saved=sqlx::query_as::<_,(i64,i64,String)>(
                    "SELECT revision,events + ticket_events * 8192,owner_id FROM log_channels WHERE server_id=$1 AND channel_id=$2")
                    .bind(scope.server.as_str()).bind(id).fetch_optional(&self.pool).await?;
                let (revision, selected, owner) = saved.unwrap_or_default();
                Route {
                    channel,
                    name: name.clone(),
                    revision,
                    selected: if owner == scope.person.as_str() {
                        selected
                    } else {
                        0
                    },
                }
            }
            (Some(InteractionKind::Button), [], Some((action, nonce))) => {
                let Some(mut route) = self.routes.take(scope, nonce).await else {
                    return Ok(session::stale());
                };
                if server.text_channels().get(&route.channel) != Some(&route.name) {
                    return Ok(session::stale());
                }
                match action {
                    "save" => return self.save_route(ctx, scope, route).await,
                    "off" => route.selected = 0,
                    key => {
                        let Some(kind) = key.parse::<usize>().ok().and_then(|i| Event::ALL.get(i))
                        else {
                            return Ok(session::stale());
                        };
                        route.selected ^= kind.bit();
                    }
                }
                route
            }
            _ => return Ok(session::stale()),
        };
        let card=Card::new().title(format!("#{} · {}",session::display(&route.name),route.channel))
            .text(tr("Only selected events go here. Anyone who can read this channel will see the IDs. Reasons stay private.",
                "Solo gli eventi selezionati arriveranno qui. Chi legge il canale vedrà gli ID. I motivi restano privati."))
            .field(tr("Events","Eventi"),labels(route.selected));
        let mut reply = ui::private(
            ui::illustrated(card, self.settings.tools_art.as_deref())
                .expect("validated tools picture"),
        );
        let id = ctx.interaction_id();
        for kind in Event::ALL {
            let checked = if route.selected & kind.bit() != 0 {
                "✓ "
            } else {
                ""
            };
            reply = reply.with_button(ui::button(
                &format!("guard:routes:{}:{id}", kind as u8),
                &format!("{checked}{}", kind.label()),
            ));
        }
        if route.selected != 0 {
            reply = reply.with_button(ui::button(
                &format!("guard:routes:off:{id}"),
                tr("Clear selection", "Deseleziona tutto"),
            ));
        }
        if !self.routes.offer(scope, ctx, route).await {
            return Ok(session::stale());
        }
        reply = reply
            .with_button(ui::primary(
                &format!("guard:routes:save:{id}"),
                tr("Save changes", "Salva modifiche"),
            ))
            .with_button(ui::button("guard:routes:0", tr("Cancel", "Annulla")));
        Ok(self.settings.navigation.private_page(ctx, reply))
    }

    async fn log_channels(
        &self,
        ctx: &Context,
        scope: &Scope,
        server: &ServerSnapshot,
        page: usize,
    ) -> Result<Reply> {
        let rows=sqlx::query_as::<_,(String,i64)>(
            "SELECT channel_id,events + ticket_events * 8192 FROM log_channels WHERE server_id=$1 AND owner_id=$2 AND (events<>0 OR ticket_events<>0) ORDER BY channel_id")
            .bind(scope.server.as_str()).bind(scope.person.as_str()).fetch_all(&self.pool).await?;
        let mut card=Card::new().title(title()).text(tr(
            "Choose a staff channel, then select its events. Save an empty selection to stop delivery.",
            "Scegli un canale dello staff e gli eventi da inviarci. Per interrompere gli invii, salva senza selezioni."));
        let mut items = picker::channels(server);
        for (id, name) in items.iter_mut() {
            if rows.iter().any(|(key, _)| key == id.as_str()) {
                name.insert_str(0, "✓ ");
            }
        }
        let active = rows
            .iter()
            .filter_map(|(channel, bits)| {
                let name = server
                    .text_channels()
                    .get(&MatadorId::parse(channel).ok()?)?;
                Some((format!("#{} · {channel}", session::display(name)), *bits))
            })
            .collect::<Vec<_>>();
        for (name, bits) in active.iter().take(5) {
            card = card.field(name, labels(*bits));
        }
        if active.len() > 5 {
            card = card.footer(format!(
                "{}: {} · ✓",
                tr("Channels", "Canali"),
                active.len()
            ));
        }
        let mut reply = ui::private(
            ui::illustrated(card, self.settings.moderation_art.as_deref())
                .expect("validated moderation picture"),
        );
        reply = picker::menu(
            reply,
            items,
            tr("Choose a channel", "Scegli un canale"),
            "guard:routes",
            page,
        );
        reply = reply
            .with_button(ui::button(
                "guard:log:0",
                tr("Security log", "Registro sicurezza"),
            ))
            .with_button(ui::button(
                SETUP,
                tr("Back to setup", "Torna alla configurazione"),
            ));
        Ok(self.settings.navigation.private_page(ctx, reply))
    }

    async fn save_route(&self, ctx: &Context, scope: &Scope, route: Route) -> Result<Reply> {
        let mut tx = self.pool.begin().await?;
        let changed = sqlx::query(
            "INSERT INTO log_channels(server_id,channel_id,owner_id,events,ticket_events,revision,changed_at)
            VALUES($1,$2,$3,$4,$5,1,$6) ON CONFLICT(server_id,channel_id) DO UPDATE SET
            owner_id=excluded.owner_id,events=excluded.events,ticket_events=excluded.ticket_events,
            revision=log_channels.revision+1,
            changed_at=excluded.changed_at WHERE log_channels.revision=$7",
        )
        .bind(scope.server.as_str())
        .bind(route.channel.as_str())
        .bind(scope.person.as_str())
        .bind(route.selected & 8191)
        .bind((route.selected >> 13) & 1)
        .bind(logbook::timestamp())
        .bind(route.revision)
        .execute(&mut *tx)
        .await?;
        if changed.rows_affected() != 1 {
            return Ok(session::stale());
        }
        audit::record(
            &mut tx,
            scope,
            ctx,
            "log.channels",
            route.channel.as_str(),
            &labels(route.selected),
        )
        .await?;
        tx.commit().await?;
        let reply = ui::note(
            tr("Saved", "Salvato"),
            &format!(
                "#{} · {}",
                session::display(&route.name),
                labels(route.selected)
            ),
        )
        .with_button(ui::button("guard:routes:0", title()))
        .with_button(ui::button(
            SETUP,
            tr("Back to setup", "Torna alla configurazione"),
        ));
        Ok(self.settings.navigation.private_page(ctx, reply))
    }
}
