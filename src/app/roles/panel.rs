use torero::Reply;
use torero::components::{Card, Menu, MenuChoice};
use torero::events::InteractionKind;

use super::*;
use crate::app::ui;
use session::display;

pub(super) enum Review {
    Configure(i64, Rule, bool),
    Personal(i64, Rule, bool),
}

fn back(reply: Reply) -> Reply {
    reply.with_button(ui::button(
        "roles:settings",
        tr("Role settings", "Gestione ruoli"),
    ))
}

fn label(rule: &Rule) -> &'static str {
    if rule.automatic {
        tr("On join", "All'ingresso")
    } else {
        tr("Optional", "Facoltativo")
    }
}

fn outcome(code: &str) -> &'static str {
    match code {
        "ok" => tr("Confirmed by Matador", "Confermato da Matador"),
        "blocked" => tr(
            "Skipped: check role and member details",
            "Saltato: verifica ruolo e membro",
        ),
        "refused" => tr(
            "Denied: check bot permissions",
            "Rifiutato: verifica i permessi del bot",
        ),
        _ => tr(
            "Not confirmed. Check Matador first.",
            "Esito incerto. Controlla su Matador.",
        ),
    }
}

impl Roles {
    pub(super) async fn handle(&self, ctx: &Context, scope: &Scope) -> Result<Reply> {
        let id = &scope.server;
        let mut policy = Policy::load(&self.pool, id).await?;
        let Some(server) = self.settings.admins.directory.server(id) else {
            return Ok(session::stale());
        };
        let manage = scope.admin
            && server.owner_id() == Some(&scope.person)
            && server.text_channels().contains_key(&scope.channel)
            && ctx
                .ids()
                .permissions
                .is_some_and(|p| p.contains(Mask::ADMINISTRATOR) || p.contains(Mask::MANAGE_ROLES));
        let rev = policy.revision;
        let args = ctx
            .component_argument()
            .unwrap_or_default()
            .split(':')
            .collect::<Vec<_>>();
        if args.first() == Some(&"pub") {
            return self.public_click(ctx, scope, &args).await;
        }
        if args.first() == Some(&"panel") {
            return panel_admin::handle(self, ctx, scope, &args, manage).await;
        }
        if ctx.kind() == Some(InteractionKind::Menu) {
            let (["pick", mode, version], [choice]) = (args.as_slice(), ctx.values()) else {
                return Ok(session::stale());
            };
            if !manage || version.parse::<i64>().ok() != Some(rev) {
                return Ok(session::denied());
            }
            let Ok(role) = MatadorId::parse(choice) else {
                return Ok(session::stale());
            };
            let rule = match *mode {
                "join" | "optional" if !policy.rules.iter().any(|r| r.role == role) => {
                    let Some(rule) = Rule::inspect(&server, id, &role, *mode == "join") else {
                        return Ok(back(ui::note(
                            tr("Choose another role", "Scegli un altro ruolo"),
                            tr(
                                "Use a standard role without moderation or channel overrides. Optional roles must have zero permissions. For community channel access open Setup, then Verification.",
                                "Scegli un ruolo senza permessi di moderazione o eccezioni nei canali. Per i ruoli facoltativi non attivare alcun permesso. Per l'accesso ai canali della community apri Configurazione, poi Verifica.",
                            ),
                        )));
                    };
                    rule
                }
                "stop" => match policy.rules.iter().find(|r| r.role == role) {
                    Some(r) => r.clone(),
                    None => return Ok(session::stale()),
                },
                _ => return Ok(session::stale()),
            };
            return Ok(self
                .review(ctx, scope, Review::Configure(rev, rule, *mode != "stop"))
                .await);
        }
        let reply = match args.as_slice() {
            [""] => {
                let mut reply = ui::scene(
                    tr("My roles", "I miei ruoli"),
                    tr(
                        "Choose a role to review the change. Only your account is affected.",
                        "Scegli un ruolo. Prima di confermare vedrai cosa cambia sul tuo profilo.",
                    ),
                    self.settings.roles_art.as_deref(),
                );
                let mut count = 0;
                for rule in policy
                    .rules
                    .iter()
                    .filter(|r| !r.automatic && r.current(&server, id))
                {
                    let Some(held) = server.member_roles(&scope.person) else {
                        return Ok(session::stale());
                    };
                    let verb = if held.contains(&rule.role) {
                        tr("Leave", "Lascia")
                    } else {
                        tr("Join", "Aggiungi")
                    };
                    reply = reply.with_button(ui::button(
                        &format!("roles:me:{rev}:{}", rule.role),
                        &format!("{verb} · {}", display(&rule.name)),
                    ));
                    count += 1;
                }
                if count == 0 {
                    reply = ui::scene(
                        tr("My roles", "I miei ruoli"),
                        tr(
                            "No optional roles are available here yet.",
                            "Non ci sono ancora ruoli tra cui scegliere.",
                        ),
                        self.settings.roles_art.as_deref(),
                    );
                }
                if manage { back(reply) } else { reply }
            }
            ["me", version, role] if version.parse::<i64>().ok() == Some(rev) => {
                let Some(rule) = policy
                    .rules
                    .iter()
                    .find(|r| !r.automatic && r.role.as_str() == *role && r.current(&server, id))
                else {
                    return Ok(session::stale());
                };
                let Some(held) = server.member_roles(&scope.person) else {
                    return Ok(session::stale());
                };
                self.review(
                    ctx,
                    scope,
                    Review::Personal(rev, rule.clone(), !held.contains(&rule.role)),
                )
                .await
            }
            ["cancel", nonce] => {
                self.pending.take(scope, nonce).await;
                ui::note(
                    tr("Cancelled", "Annullato"),
                    tr("No role changed.", "Nessun ruolo modificato."),
                )
                .with_button(ui::button("roles", tr("My roles", "I miei ruoli")))
            }
            ["apply", nonce] => match self.pending.take(scope, nonce).await {
                Some(Review::Personal(v, rule, add))
                    if v == rev && policy.rules.contains(&rule) =>
                {
                    let assignment = Assignment {
                        server: id,
                        person: &scope.person,
                        rule: &rule,
                        revision: v,
                        add,
                    };
                    let result = assignment
                        .apply(&self.pool, &self.settings, &self.client)
                        .await?;
                    ui::note(outcome(result), &display(&rule.name))
                        .with_button(ui::button("roles", tr("Refresh", "Aggiorna")))
                }
                Some(Review::Configure(v, rule, enable)) if manage && v == rev => {
                    if enable {
                        if crate::app::guard::reserved(&self.pool, id, &rule.role).await?
                            || crate::app::tickets::staff_role_reserved(&self.pool, id, &rule.role)
                                .await?
                        {
                            return Ok(session::denied());
                        }
                        if !rule.current(&server, id)
                            || policy.rules.iter().any(|r| r.role == rule.role)
                        {
                            return Ok(session::stale());
                        }
                        if policy
                            .rules
                            .iter()
                            .filter(|r| r.automatic == rule.automatic)
                            .count()
                            >= if rule.automatic { 3 } else { 10 }
                        {
                            return Ok(back(ui::note(
                                tr("Role limit", "Limite ruoli"),
                                tr(
                                    "Choose up to 3 join roles and 10 optional roles.",
                                    "Puoi scegliere 3 ruoli all'ingresso e 10 facoltativi.",
                                ),
                            )));
                        }
                        policy.rules.push(rule);
                    } else {
                        policy.rules.retain(|r| r.role != rule.role);
                    }
                    if !policy.save(&self.pool, id).await? {
                        return Ok(session::stale());
                    }
                    policy.revision += 1;
                    settings(&policy, &server, id, self.settings.roles_art.as_deref())
                }
                _ => session::stale(),
            },
            _ if !manage => ui::note(
                tr("Role management", "Gestione ruoli"),
                tr(
                    "The configured server owner needs Manage roles here.",
                    "Il proprietario configurato deve avere il permesso di gestire i ruoli in questo canale.",
                ),
            ),
            ["settings"] => self.settings.navigation.private_page(
                ctx,
                settings(&policy, &server, id, self.settings.roles_art.as_deref()),
            ),
            ["log"] => self
                .settings
                .navigation
                .private_page(ctx, self.log(id).await?),
            ["choose", mode, page] if matches!(*mode, "join" | "optional" | "stop") => {
                let Ok(page) = page.parse::<u16>() else {
                    return Ok(session::stale());
                };
                self.settings.navigation.private_page(
                    ctx,
                    picker(
                        &server,
                        id,
                        &policy,
                        mode,
                        page,
                        self.settings.roles_art.as_deref(),
                    ),
                )
            }
            _ => session::stale(),
        };
        Ok(reply)
    }

    async fn review(&self, ctx: &Context, scope: &Scope, action: Review) -> Reply {
        let (rule, verb, description) = match &action {
            Review::Configure(_, r, false) => (
                r,
                tr("Stop offering this role", "Disattiva regola"),
                tr(
                    "Existing members keep this role.",
                    "Chi ha già il ruolo lo manterrà.",
                ),
            ),
            Review::Configure(_, r, true) if r.automatic => (
                r,
                tr("Assign on join", "Assegna all'ingresso"),
                tr(
                    "Only future arrivals. No bots or existing members.",
                    "Solo per i prossimi ingressi. Esclude i bot e chi è già nel server.",
                ),
            ),
            Review::Configure(_, r, true) => (
                r,
                tr("Offer in /roles", "Offri in /roles"),
                tr(
                    "Members can add or remove this role themselves.",
                    "I membri potranno aggiungere o lasciare questo ruolo.",
                ),
            ),
            Review::Personal(_, r, true) => (
                r,
                tr("Add role", "Aggiungi ruolo"),
                tr(
                    "Add this role to your profile?",
                    "Vuoi aggiungerlo al tuo profilo?",
                ),
            ),
            Review::Personal(_, r, false) => (
                r,
                tr("Leave role", "Lascia ruolo"),
                tr(
                    "Remove this role from your profile?",
                    "Vuoi rimuoverlo dal tuo profilo?",
                ),
            ),
        };
        let mut card = Card::new()
            .title(verb)
            .text(description)
            .field(display(&rule.name), rule.role.to_string());
        if matches!(action, Review::Configure(_, _, true)) {
            card = card
                .field(tr("Permissions", "Permessi"), rule.permissions())
                .footer(tr(
                    "No visible channel overrides. Check private access in Matador first.",
                    "Nessuna eccezione visibile. Controlla prima gli accessi privati su Matador.",
                ));
        }
        if !self.pending.offer(scope, ctx, action).await {
            return session::stale();
        }
        let id = ctx.interaction_id();
        ui::private(card)
            .with_button(ui::primary(&format!("roles:apply:{id}"), verb))
            .with_button(ui::button(
                &format!("roles:cancel:{id}"),
                tr("Cancel", "Annulla"),
            ))
    }

    async fn log(&self, id: &ServerId) -> Result<Reply> {
        let events=sqlx::query_as::<_,(String,String,String,String,i64)>(
            "SELECT person,label,action,outcome,happened FROM role_events WHERE server_id=$1 ORDER BY sequence DESC LIMIT 8")
            .bind(id.as_str()).fetch_all(&self.pool).await?;
        let mut card = Card::new().title(tr("Recent role changes", "Attività ruoli"));
        if events.is_empty() {
            card = card.text(tr(
                "No assignments attempted yet.",
                "Ancora nessun tentativo di assegnazione.",
            ))
        }
        for (person, name, action, result, time) in events {
            let action = match action.as_str() {
                "join" => tr("Join", "Ingresso"),
                "add" => tr("Add", "Aggiunta"),
                _ => tr("Leave", "Rimozione"),
            };
            card = card.field(
                format!("{action} · {}", display(&name)),
                format!("{} · {person} · {}", outcome(&result), session::age(time)),
            );
        }
        let card = ui::illustrated(card, self.settings.roles_art.as_deref())
            .expect("validated roles picture");
        Ok(back(ui::private(card)))
    }
}

fn settings(
    policy: &Policy,
    server: &ServerSnapshot,
    id: &ServerId,
    picture: Option<&str>,
) -> Reply {
    let mut card=Card::new().title(tr("Server roles","Ruoli del server")).text(tr(
        "Give new members a role on arrival. Offer interests and notification groups in /roles.",
        "Assegna ruoli a chi entra. Per interessi e notifiche lascia scegliere ai membri con /roles."));
    for rule in &policy.rules {
        card = card.field(
            display(&rule.name),
            if rule.current(server, id) {
                label(rule)
            } else {
                tr("Check this rule", "Da verificare")
            },
        );
    }
    let mut reply = ui::private(ui::illustrated(card, picture).expect("validated role picture"))
        .with_button(ui::primary(
            "roles:choose:join:0",
            tr("On join", "All'ingresso"),
        ))
        .with_button(ui::button(
            "roles:choose:optional:0",
            tr("Optional roles", "Ruoli facoltativi"),
        ));
    if !policy.rules.is_empty() {
        reply = reply.with_button(ui::button(
            "roles:choose:stop:0",
            tr("Stop a rule", "Disattiva regola"),
        ));
    }
    reply
        .with_button(ui::button(
            "roles:panel",
            tr("Public panels", "Pannelli pubblici"),
        ))
        .with_button(ui::button("roles:log", tr("Activity", "Attività")))
        .with_button(ui::button("open-setup", tr("Setup", "Configurazione")))
}

fn picker(
    server: &ServerSnapshot,
    id: &ServerId,
    policy: &Policy,
    mode: &str,
    page: u16,
    picture: Option<&str>,
) -> Reply {
    let mut rows = if mode == "stop" {
        policy
            .rules
            .iter()
            .map(|r| (&r.role, r.name.as_str()))
            .collect::<Vec<_>>()
    } else {
        server
            .roles()
            .into_iter()
            .flat_map(|map| map.keys())
            .filter(|r| {
                r.as_str() != id.as_str() && !policy.rules.iter().any(|old| old.role == **r)
            })
            .filter_map(|r| Some((r, server.role_name(r)?)))
            .collect()
    };
    rows.sort_by_key(|(role, name)| (*name, role.as_str()));
    let first = usize::from(page) * 20;
    let choices = rows
        .iter()
        .skip(first)
        .take(20)
        .map(|(role, name)| {
            MenuChoice::new(
                role.to_string(),
                format!(
                    "{} · {role}",
                    display(name).chars().take(40).collect::<String>()
                ),
            )
            .expect("named role")
        })
        .collect::<Vec<_>>();
    if choices.is_empty() {
        return back(ui::note(
            tr("No roles to select", "Nessun ruolo disponibile"),
            tr(
                "Create a role in Matador first, or check the existing rules.",
                "Crea prima un ruolo su Matador o controlla le regole già attive.",
            ),
        ));
    }
    let title = match mode {
        "join" => tr("Role on arrival", "Ruolo all'ingresso"),
        "optional" => tr("Optional role", "Ruolo facoltativo"),
        _ => tr("Stop a rule", "Disattiva regola"),
    };
    let menu = Menu::new(
        ui::component(&format!("roles:pick:{mode}:{}", policy.revision)),
        Some(title.into()),
        choices,
    )
    .expect("role page");
    let mut reply = ui::scene(
        title,
        tr(
            "Select a role to check it before confirming.",
            "Scegli il ruolo per controllarlo prima di confermare.",
        ),
        picture,
    )
    .with_menu(menu);
    if page > 0 {
        reply = reply.with_button(ui::button(
            &format!("roles:choose:{mode}:{}", page - 1),
            tr("Previous", "Indietro"),
        ))
    }
    if first + 20 < rows.len() {
        reply = reply.with_button(ui::button(
            &format!("roles:choose:{mode}:{}", page + 1),
            tr("Next", "Avanti"),
        ))
    }
    back(reply)
}
