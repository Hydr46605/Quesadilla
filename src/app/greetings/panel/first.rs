use torero::components::{Button, Card};
use torero::ids::{MatadorId, ServerId};
use torero::{Context, Reply, Result};

use super::setup::{Origin, Plan};
use super::view::control;
use super::{Owner, Panel, Step, expired, unavailable};
use crate::app::greetings::SETUP;
use crate::app::language::{Language, tr};
use crate::app::permissions::{Feature, checks};
use crate::app::ui;

#[derive(Clone, Copy, Default)]
pub(super) struct Checklist {
    selected: i64,
    revision: i64,
    stage: Stage,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Stage {
    #[default]
    Welcome,
    Choose,
    Check,
    Inspect,
    Done,
}

impl Panel {
    async fn checklist(&self, server: &ServerId) -> sqlx::Result<Checklist> {
        let row = sqlx::query_as::<_, (i64, String, i64)>(
            "SELECT selection,stage,revision FROM setup_checklists WHERE server_id=$1",
        )
        .bind(server.as_str())
        .fetch_optional(&self.store.pool())
        .await?;
        Ok(match row {
            None => Checklist::default(),
            Some((selected, stage, revision)) => Checklist {
                selected,
                revision,
                stage: match stage.as_str() {
                    "done" => Stage::Done,
                    "check" => Stage::Check,
                    _ => Stage::Choose,
                },
            },
        })
    }

    async fn save_checklist(
        &self,
        server: &ServerId,
        state: &mut Checklist,
        language: Language,
    ) -> sqlx::Result<bool> {
        let stage = match state.stage {
            Stage::Welcome | Stage::Inspect => return Ok(false),
            Stage::Choose => "choose",
            Stage::Check => "check",
            Stage::Done => "done",
        };
        let mut tx = self.store.pool().begin().await?;
        let updated = sqlx::query(
            "INSERT INTO setup_checklists(server_id,selection,stage,revision) VALUES ($1,$2,$3,1)
            ON CONFLICT(server_id) DO UPDATE SET selection=excluded.selection,stage=excluded.stage,
            revision=setup_checklists.revision+1 WHERE setup_checklists.revision=$4",
        )
        .bind(server.as_str())
        .bind(state.selected)
        .bind(stage)
        .bind(state.revision)
        .execute(&mut *tx)
        .await?;
        if updated.rows_affected() != 1 {
            return Ok(false);
        }
        if state.revision == 0 || language != Language::current() {
            let changed = sqlx::query(
                "INSERT INTO server_language(server_id,language) VALUES($1,$2)
                 ON CONFLICT(server_id) DO UPDATE SET language=excluded.language
                 WHERE server_language.language=$3",
            )
            .bind(server.as_str())
            .bind(language.code())
            .bind(Language::current().code())
            .execute(&mut *tx)
            .await?;
            if changed.rows_affected() != 1 {
                return Ok(false);
            }
        }
        tx.commit().await?;
        state.revision += 1;
        Ok(true)
    }

    pub(super) async fn enter(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
    ) -> Result<Reply> {
        match self.checklist(&owner.0).await {
            Ok(state) if state.stage == Stage::Done => self.start(ctx, owner, channel).await,
            Ok(state) => self.first_screen(ctx, owner, channel, state).await,
            Err(_) => Ok(unavailable()),
        }
    }

    pub(super) async fn resume(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
    ) -> Result<Reply> {
        let Ok(state) = self.checklist(&owner.0).await else {
            return Ok(unavailable());
        };
        self.first_screen(ctx, owner, channel, state).await
    }

    pub(super) async fn first_action(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
        mut state: Checklist,
        action: &str,
    ) -> Result<Reply> {
        let mut language = Language::current();
        match (state.stage, action) {
            (Stage::Welcome, "skip") => return self.start(ctx, owner, channel).await,
            (Stage::Welcome, code) => {
                let Some(chosen) = Language::parse(code) else {
                    return Ok(expired());
                };
                language = chosen;
                state.stage = Stage::Choose;
            }
            (Stage::Check | Stage::Inspect, "refresh") => {
                return self.first_screen(ctx, owner, channel, state).await;
            }
            (Stage::Done, "permissions") if state.selected != 0 => {
                state.stage = Stage::Inspect;
                return self.first_screen(ctx, owner, channel, state).await;
            }
            (Stage::Inspect, "summary") => return self.resume(ctx, owner, channel).await,
            (Stage::Done, "greetings") if state.selected & Feature::Messages.flag() != 0 => {
                return self.choose(ctx, owner, channel, Plan::default()).await;
            }
            (Stage::Done, "icons") if state.selected & Feature::Icons.flag() != 0 => {
                return self
                    .offer_icons(ctx, owner, channel, Step::Icons(Origin::Setup))
                    .await;
            }
            (Stage::Done | Stage::Check, "edit") => state.stage = Stage::Choose,
            (Stage::Choose, "language") => {
                state.stage = Stage::Welcome;
                return self.first_screen(ctx, owner, channel, state).await;
            }
            (Stage::Choose, "review") => {
                state.stage = if state.selected == 0 {
                    Stage::Done
                } else {
                    Stage::Check
                }
            }
            (Stage::Check, "finish") => state.stage = Stage::Done,
            (Stage::Choose, key) => {
                let Some(feature) = Feature::ALL.into_iter().find(|f| f.key() == key) else {
                    return Ok(expired());
                };
                state.selected ^= feature.flag();
            }
            _ => return Ok(expired()),
        }
        match self.save_checklist(&owner.0, &mut state, language).await {
            Ok(true) => {}
            Ok(false) => return Ok(expired()),
            Err(_) => return Ok(unavailable()),
        }
        language
            .scope(self.first_screen(ctx, owner, channel, state))
            .await
    }

    async fn first_screen(
        &self,
        ctx: &Context,
        owner: Owner,
        channel: &MatadorId,
        state: Checklist,
    ) -> Result<Reply> {
        let id = ctx.interaction_id();
        let mut reply = match state.stage {
            Stage::Welcome => ui::scene(
                tr("Welcome to Quesadilla", "Benvenuto su Quesadilla"),
                tr(
                    "Choose the server language.",
                    "Scegli la lingua del server.",
                ),
                self.settings.arrival_art.as_deref(),
            ),
            Stage::Choose => ui::scene(
                &format!(
                    "{} · {}/{}",
                    tr("What do you need?", "Cosa ti serve?"),
                    state.selected.count_ones(),
                    Feature::ALL.len()
                ),
                tr(
                    "Select the shortcuts you want in your checklist. Tap again to remove one.",
                    "Scegli le scorciatoie per il riepilogo. Tocca di nuovo una voce per rimuoverla.",
                ),
                self.settings.setup.as_deref(),
            ),
            Stage::Check | Stage::Inspect => ui::private(ui::illustrated(
                checks(&self.settings.admins.directory, ctx, state.selected),
                self.settings.tools_art.as_deref(),
            )?),
            Stage::Done => {
                let Ok((welcome, goodbye)) = self.saved_greetings(&owner.0).await else {
                    return Ok(unavailable());
                };
                let mut card = Card::new()
                    .title(tr("Checklist", "Riepilogo"))
                    .text(if state.selected == 0 {
                        tr(
                            "Open settings to configure your server.",
                            "Apri le impostazioni per configurare il server.",
                        )
                    } else {
                        tr(
                            "Open a shortcut below to configure it.",
                            "Apri una delle scorciatoie qui sotto per configurarla.",
                        )
                    })
                    .field(tr("Language", "Lingua"), Language::current().name());
                for g in [welcome, goodbye]
                    .into_iter()
                    .flatten()
                    .filter(|g| g.enabled)
                {
                    card = card.field(
                        g.kind.event(),
                        super::channels::label(&self.settings, &owner.0, channel, &g.channel),
                    );
                }
                if let Some(count) = self.icons_for(&owner.0).count() {
                    card = card.field(
                        tr("Icons", "Icone"),
                        format!("{count}/{}", crate::app::icon::Icon::ALL.len()),
                    );
                }
                let pool = self.store.pool();
                let Ok(count) = crate::app::roles::automatic_count(&pool, &owner.0).await else {
                    return Ok(unavailable());
                };
                let Ok(tickets) = sqlx::query_scalar::<_, i64>(
                    "SELECT accepting FROM ticket_settings WHERE server_id=$1",
                )
                .bind(owner.0.as_str())
                .fetch_optional(&pool)
                .await
                else {
                    return Ok(unavailable());
                };
                card = card
                    .field(tr("Automatic roles", "Ruoli automatici"), count.to_string())
                    .field(
                        tr("Ticket", "Ticket"),
                        match tickets {
                            Some(1) | None => tr("On", "Attivo"),
                            Some(_) => tr("Off", "Disattivato"),
                        },
                    );
                ui::private(ui::illustrated(card, self.settings.home.as_deref())?)
            }
        };
        let button = |key: &str, label: &str| Button::action(control(key, id)?, label);
        match state.stage {
            Stage::Welcome => {
                for lang in Language::ALL {
                    reply = reply.with_button(button(lang.code(), lang.name())?);
                }
                reply = reply.with_button(button("skip", tr("Maybe later", "Non ora"))?);
            }
            Stage::Choose => {
                for f in Feature::ALL {
                    let prefix = if state.selected & f.flag() != 0 {
                        "✓ "
                    } else {
                        ""
                    };
                    reply = reply.with_button(button(f.key(), &format!("{prefix}{}", f.title()))?);
                }
                reply = reply
                    .with_button(Button::main_action(
                        control("review", id)?,
                        if state.selected == 0 {
                            tr("Skip", "Salta")
                        } else {
                            tr("Continue", "Continua")
                        },
                    )?)
                    .with_button(button("language", tr("Language", "Lingua"))?);
            }
            Stage::Inspect => {
                reply = reply
                    .with_button(button("summary", tr("Back", "Indietro"))?)
                    .with_button(button("refresh", tr("Refresh", "Aggiorna"))?);
            }
            Stage::Check => {
                reply = reply
                    .with_button(Button::main_action(
                        control("finish", id)?,
                        tr("Save checklist", "Salva riepilogo"),
                    )?)
                    .with_button(button("refresh", tr("Refresh", "Aggiorna"))?)
                    .with_button(button("edit", tr("Back", "Indietro"))?);
            }
            Stage::Done => {
                for f in Feature::ALL
                    .into_iter()
                    .filter(|f| state.selected & f.flag() != 0)
                {
                    reply = reply.with_button(match f {
                        Feature::Messages => button("greetings", f.title())?,
                        Feature::Icons => button("icons", f.title())?,
                        Feature::Roles => ui::button("roles:settings", f.title()),
                        Feature::Moderation => ui::button("moderate", f.title()),
                        Feature::Filters => ui::button("filters", f.title()),
                        Feature::Tickets => ui::button("desk:settings", f.title()),
                    });
                }
                if state.selected != 0 {
                    reply = reply.with_button(button(
                        "permissions",
                        tr("Bot permissions", "Permessi del bot"),
                    )?);
                }
                reply = reply
                    .with_button(ui::button(
                        "guard:routes:0",
                        tr("Log channels", "Canali di log"),
                    ))
                    .with_button(ui::button(
                        "verify:settings",
                        tr("Verification", "Verifica"),
                    ))
                    .with_button(ui::primary(SETUP, tr("Server settings", "Impostazioni")))
                    .with_button(button(
                        "edit",
                        tr("Change selection", "Modifica selezione"),
                    )?);
            }
        }
        self.show_step(ctx, owner, channel, Step::First(state), reply)
            .await
    }
}
