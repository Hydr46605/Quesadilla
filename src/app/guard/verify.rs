mod access;
mod challenge;
mod image;
mod settings;

use torero::commands::PermissionMask as Mask;
use torero::components::{Button, Card};
use torero::messages::MessagePayload;

use super::*;
use crate::app::icon::{Icon, Icons};
use crate::app::{roles, tickets};

use self::access::Access;
pub(super) use self::access::Page;
pub(super) use challenge::Challenges;

#[derive(Default, PartialEq)]
struct Policy {
    revision: i64,
    owner: String,
    role: Option<MatadorId>,
    name: String,
    access: Access,
}

impl Policy {
    async fn load(pool: &AnyPool, server: &ServerId) -> Result<Self> {
        let row = sqlx::query_as::<_, (i64, String, Option<String>, String, String)>(
            "SELECT revision,owner_id,role_id,role_name,approved_access FROM verification_roles WHERE server_id=$1",
        )
        .bind(server.as_str())
        .fetch_optional(pool)
        .await?;
        let Some((revision, owner, role, name, access)) = row else {
            return Ok(Self::default());
        };
        let role = role
            .as_deref()
            .map(MatadorId::parse)
            .transpose()
            .map_err(|_| sqlx::Error::Protocol("invalid verification role".into()))?;
        Ok(Self {
            revision,
            owner,
            role,
            name,
            access: if access.is_empty() {
                Access::default()
            } else {
                serde_json::from_str(&access)
                    .map_err(|_| sqlx::Error::Protocol("invalid verification access".into()))?
            },
        })
    }
}

pub(crate) async fn reserved(pool: &AnyPool, server: &ServerId, role: &MatadorId) -> Result<bool> {
    Ok(Policy::load(pool, server).await?.role.as_ref() == Some(role))
}

pub(super) struct Change {
    policy: Policy,
    publish: Option<Destination>,
}

enum Destination {
    Here,
    Channel(MatadorId, String),
}

fn instructions() -> &'static str {
    tr(
        "Choose a role below mine. Member may have community permissions and channel rules, but no staff powers. Do not assign it at entry or through /roles.",
        "Scegli un ruolo sotto il mio. Member può avere permessi della community e regole nei canali, ma non poteri da staff. Non assegnarlo all'ingresso o tramite /roles.",
    )
}

fn help() -> Reply {
    ui::note(
        tr("How it works", "Come funziona"),
        tr(
            "Enter the letters and numbers in your private image to get the role. Can't read it? Request another image or ask staff. No external sign-in.",
            "Scrivi lettere e numeri dell'immagine privata per ricevere il ruolo. Se non riesci a leggerli, cambia immagine o chiedi allo staff. Nessun accesso esterno.",
        ),
    )
}

impl Guard {
    fn panel_card(&self, scope: &Scope, policy: &Policy) -> Card {
        let icons = Icons::lookup(Some(&self.settings.admins.directory), Some(&scope.server));
        let text = icons.text(
            Icon::Shield,
            tr(
                "Read a private code to receive your role.",
                "Leggi un codice privato per ricevere il ruolo.",
            ),
        );
        let card = Card::new()
            .title(tr("At the gate", "Al cancello"))
            .text(text)
            .footer(format!(
                "{}: {}",
                tr("Role", "Ruolo"),
                session::display(&policy.name)
            ));
        ui::illustrated(card, self.settings.guard_art.as_deref()).expect("validated guard picture")
    }

    fn controls(policy: &Policy) -> [Button; 2] {
        [
            ui::primary(
                &format!("verify:begin:{}", policy.revision),
                tr("Verify", "Verifica"),
            ),
            ui::button("verify:help", tr("How it works", "Come funziona")),
        ]
    }

    fn panel(&self, scope: &Scope, policy: &Policy) -> Reply {
        let [begin, help] = Self::controls(policy);
        Reply::default()
            .without_previews()
            .with_card(self.panel_card(scope, policy))
            .with_button(begin)
            .with_button(help)
    }

    async fn valid_role(&self, scope: &Scope, policy: &Policy) -> Result<bool> {
        let Some(role) = &policy.role else {
            return Ok(false);
        };
        if roles::offered(&self.pool, &scope.server, role).await?
            || tickets::staff_role_reserved(&self.pool, &scope.server, role).await?
            || Graph::load(&self.pool, &scope.server)
                .await?
                .protected(role)
        {
            return Ok(false);
        }
        let Some(bot) = self.settings.admins.directory.bot_id() else {
            return Ok(false);
        };
        let Some(server) = self.snapshot(scope) else {
            return Ok(false);
        };
        Ok(server
            .owner_id()
            .is_some_and(|id| id.as_str() == policy.owner)
            && server.role_name(role) == Some(&policy.name)
            && Self::eligible_role(scope, &server, &bot, role)
            && Access::inspect(&server, role).as_ref() == Some(&policy.access))
    }

    fn eligible_role(
        scope: &Scope,
        server: &ServerSnapshot,
        bot: &MatadorId,
        role: &MatadorId,
    ) -> bool {
        let Some(held) = server.member_roles(bot) else {
            return false;
        };
        let Some(position) = server.role_position(role).filter(|pos| *pos > 0) else {
            return false;
        };
        let Some(name) = server.role_name(role) else {
            return false;
        };
        role.as_str() != scope.server.as_str()
            && !matches!(name.to_lowercase().as_str(), "everyone" | "@everyone")
            && !held.contains(role)
            && held
                .iter()
                .any(|r| server.role_position(r).is_some_and(|p| p > position))
            && server
                .listed_role_bits(bot)
                .is_some_and(|p| p.contains(Mask::MANAGE_ROLES) || p.contains(Mask::ADMINISTRATOR))
    }

    pub(super) async fn verification(
        &self,
        ctx: &Context,
        scope: &Scope,
        arg: &str,
    ) -> Result<Reply> {
        if arg == "help" {
            return Ok(help());
        }
        let mut policy = Policy::load(&self.pool, &scope.server).await?;
        if matches!(arg, "settings" | "guide")
            || arg.starts_with("role:")
            || arg.starts_with("channel:")
            || arg.starts_with("next:")
            || arg.starts_with("blocked:")
            || arg.starts_with("review:")
        {
            if !self.owner(ctx, scope) {
                return Ok(session::denied());
            }
            if arg == "guide" {
                return Ok(self.settings.navigation.private_page(ctx, access::guide()));
            }
            if let Some(id) = arg.strip_prefix("next:") {
                return self.next_rules(ctx, scope, id).await;
            }
            return self.verify_settings(ctx, scope, policy, arg).await;
        }
        if let Some((op, nonce)) = arg.split_once(':') {
            return self.solve(ctx, scope, policy, op, nonce).await;
        }
        if ctx.kind() == Some(InteractionKind::Form) {
            return Ok(session::stale());
        }
        let owner = self.owner(ctx, scope);
        let title = tr("Verification", "Verifica");
        if !ctx.event().options.is_empty() {
            if !owner || !ctx.is_command() {
                return Ok(session::denied());
            }
            let (Ok(Some(role)), Some(server)) =
                (ctx.matador_id_option("role"), self.snapshot(scope))
            else {
                return Ok(session::stale());
            };
            return self.review_role(ctx, scope, policy, &server, role).await;
        }
        if !owner && !arg.is_empty() {
            return Ok(session::denied());
        }
        if arg == "disable" && policy.role.is_some() {
            policy.role = None;
            policy.name.clear();
            policy.access = Access::default();
            return Ok(self
                .review(
                    ctx,
                    scope,
                    Review::Verify(Change {
                        policy,
                        publish: None,
                    }),
                    ui::note(title, tr("Disable verification", "Disattiva verifica")),
                )
                .await);
        }
        if !self.valid_role(scope, &policy).await? {
            if !owner {
                return Ok(session::denied());
            }
            return self.verify_settings(ctx, scope, policy, "settings").await;
        }
        let mut preview = self.panel(scope, &policy).private();
        if owner {
            if arg == "publish" {
                let Some(server) = self.snapshot(scope) else {
                    return Ok(session::stale());
                };
                if !access::entry_channel(&server, scope, &scope.channel) {
                    return Ok(access::blocked_entry());
                }
                let reply = ui::private(self.panel_card(scope, &policy)).with_card(
                    Card::new()
                        .title(tr("Publish here", "Pubblica qui"))
                        .text(format!("ID {}", scope.channel)),
                );
                return Ok(self
                    .review(
                        ctx,
                        scope,
                        Review::Verify(Change {
                            policy,
                            publish: Some(Destination::Here),
                        }),
                        reply,
                    )
                    .await);
            }
            preview = preview
                .with_button(ui::button("verify:settings", tr("Setup", "Configurazione")))
                .with_button(ui::button(
                    "verify:publish",
                    tr("Publish here", "Pubblica qui"),
                ))
                .with_button(ui::button(
                    "verify:disable",
                    tr("Disable verification", "Disattiva verifica"),
                ));
        }
        Ok(preview)
    }

    pub(super) async fn save_verification(
        &self,
        ctx: &Context,
        scope: &Scope,
        change: Change,
    ) -> Result<Reply> {
        let policy = change.policy;
        if !self.owner(ctx, scope)
            || (policy.role.is_some() && !self.valid_role(scope, &policy).await?)
        {
            return Ok(session::denied());
        }
        if let Some(destination) = change.publish {
            if policy != Policy::load(&self.pool, &scope.server).await? {
                return Ok(session::stale());
            }
            if let Destination::Channel(channel, name) = destination {
                return self
                    .publish_panel(ctx, scope, &policy, channel, &name)
                    .await;
            }
            let Some(server) = self.snapshot(scope) else {
                return Ok(session::stale());
            };
            if !access::entry_channel(&server, scope, &scope.channel) {
                return Ok(access::blocked_entry());
            }
            return Ok(self.panel(scope, &policy));
        }
        let approved = serde_json::to_string(&policy.access)
            .map_err(|_| sqlx::Error::Protocol("invalid verification access".into()))?;
        let mut tx = self.pool.begin().await?;
        let row = sqlx::query(
            "INSERT INTO verification_roles(server_id,owner_id,role_id,role_name,revision,approved_access)
             VALUES($1,$2,$3,$4,1,$5)
             ON CONFLICT(server_id) DO UPDATE SET owner_id=$2,role_id=$3,role_name=$4,
             approved_access=$5,panel_channel=NULL,revision=verification_roles.revision+1
             WHERE verification_roles.revision=$6",
        )
        .bind(scope.server.as_str())
        .bind(scope.person.as_str())
        .bind(policy.role.as_ref().map(MatadorId::as_str))
        .bind(policy.name)
        .bind(approved)
        .bind(policy.revision)
        .execute(&mut *tx)
        .await?;
        if row.rows_affected() != 1 {
            return Ok(session::stale());
        }
        audit::record(
            &mut tx,
            scope,
            ctx,
            "verify.role",
            policy.role.as_ref().map_or("off", MatadorId::as_str),
            "",
        )
        .await?;
        tx.commit().await?;
        if policy.role.is_some() {
            let saved = Policy::load(&self.pool, &scope.server).await?;
            if saved.revision != policy.revision + 1 {
                return Ok(session::stale());
            }
            return self.verify_settings(ctx, scope, saved, "saved").await;
        }
        Ok(confirmed().with_button(ui::button(
            "verify:settings",
            tr("Verification", "Verifica"),
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn upgrade_keeps_legacy_panels_without_approving_new_access() {
        sqlx::any::install_default_drivers();
        let pool = sqlx::any::AnyPoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        let migrations = sqlx::migrate!("./migrations");
        migrations.run_to(17, &pool).await.unwrap();
        sqlx::query(
            "INSERT INTO verification_roles(server_id,owner_id,role_id,role_name,revision,panel_channel)
             VALUES('10','20','11','Member',7,'30'),('12','21',NULL,'',5,NULL)",
        )
        .execute(&pool)
        .await
        .unwrap();
        migrations.run(&pool).await.unwrap();
        let policy = Policy::load(&pool, &ServerId::parse("10").unwrap())
            .await
            .unwrap();
        assert!(policy.access == Access::default());
        assert_eq!(policy.revision, 7);
        assert_eq!(policy.role.unwrap().as_str(), "11");
        let channel: String =
            sqlx::query_scalar("SELECT panel_channel FROM verification_roles WHERE server_id='10'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(channel, "30");
        let disabled = Policy::load(&pool, &ServerId::parse("12").unwrap())
            .await
            .unwrap();
        assert!(disabled.role.is_none());
        assert_eq!(disabled.revision, 5);
    }
}
