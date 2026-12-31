use sqlx::Result;
use torero::components::{Card, CardColor, Form, FormField, Menu, MenuChoice};
use torero::events::InteractionKind;
use torero::ids::MatadorId;
use torero::{Context, Reply};

use super::panels::{
    MAX_PANELS_PER_SERVER, MAX_ROLES_PER_PANEL, PanelItem, PanelMode, PanelState, PanelStore,
    RolePanel, RoleRisk, assignable, operationally_reserved, payload,
};
use super::{Roles, tr};
use crate::app::session::{self, Scope};
use crate::app::ui;
use crate::config::artwork;

#[derive(Clone)]
pub(super) struct Draft {
    panel_id: String,
    editing_revision: Option<i64>,
    existing_message: Option<MatadorId>,
    existing_state: Option<PanelState>,
    original_channel: Option<MatadorId>,
    mode: PanelMode,
    items: Vec<PanelItem>,
    title: String,
    body: String,
    picture: Option<String>,
    color: Option<String>,
    channel: MatadorId,
    risks_confirmed: bool,
}

impl Draft {
    fn new(scope: &Scope, id: String) -> Self {
        Self {
            panel_id: id,
            editing_revision: None,
            existing_message: None,
            existing_state: None,
            original_channel: None,
            mode: PanelMode::Toggle,
            items: Vec::new(),
            title: String::new(),
            body: String::new(),
            picture: None,
            color: None,
            channel: scope.channel.clone(),
            risks_confirmed: false,
        }
    }

    fn from(panel: &RolePanel, items: &[PanelItem]) -> Self {
        Self {
            panel_id: panel.id.clone(),
            editing_revision: Some(panel.revision),
            existing_message: panel.message.clone(),
            existing_state: Some(panel.state),
            original_channel: Some(panel.channel.clone()),
            mode: panel.mode,
            items: items.to_vec(),
            title: panel.title.clone(),
            body: panel.body.clone(),
            picture: panel.picture.clone(),
            color: panel.color.clone(),
            channel: panel.channel.clone(),
            risks_confirmed: false,
        }
    }

    fn materialize(&self, scope: &Scope, revision: i64) -> (RolePanel, Vec<PanelItem>) {
        (
            RolePanel {
                server: scope.server.clone(),
                id: self.panel_id.clone(),
                channel: self.channel.clone(),
                message: self.existing_message.clone(),
                owner: scope.person.clone(),
                mode: self.mode,
                title: self.title.clone(),
                body: self.body.clone(),
                picture: self.picture.clone(),
                color: self.color.clone(),
                state: PanelState::Paused,
                revision,
            },
            self.items.clone(),
        )
    }
}

pub(super) async fn handle(
    roles: &Roles,
    ctx: &Context,
    scope: &Scope,
    args: &[&str],
    manage: bool,
) -> Result<Reply> {
    if !manage {
        return Ok(session::denied());
    }
    if ctx.kind() == Some(InteractionKind::Menu) {
        return menu(roles, ctx, scope, args).await;
    }
    if ctx.kind() == Some(InteractionKind::Form) {
        return form(roles, ctx, scope, args).await;
    }
    let reply = match args {
        ["panel"] => home(roles, ctx, scope).await?,
        ["panel", "new"] => start(roles, ctx, scope, None).await?,
        ["panel", "mode", nonce, mode] => choose_mode(roles, ctx, scope, nonce, mode).await?,
        ["panel", "add", nonce] => add_role(roles, ctx, scope, nonce).await?,
        ["panel", "roles-page", nonce, page] => role_page(roles, ctx, scope, nonce, page).await?,
        ["panel", "content", nonce] => content_form(roles, ctx, scope, nonce).await?,
        ["panel", "labels-form", nonce] => labels_form(roles, ctx, scope, nonce).await?,
        ["panel", "color-form", nonce] => panel_color_form(roles, ctx, scope, nonce).await?,
        ["panel", "picture-form", nonce] => panel_picture_form(roles, ctx, scope, nonce).await?,
        ["panel", "ack1", nonce] => acknowledge(roles, ctx, scope, nonce, 1).await?,
        ["panel", "ack2", nonce] => acknowledge(roles, ctx, scope, nonce, 2).await?,
        ["panel", "publish", nonce] => publish(roles, ctx, scope, nonce).await?,
        ["panel", "open", id] => detail(roles, ctx, scope, id).await?,
        ["panel", "pause", id, revision] => pause(roles, ctx, scope, id, revision).await?,
        ["panel", "resume", id, revision] => resume(roles, ctx, scope, id, revision).await?,
        ["panel", "repair", id, revision] => repair(roles, ctx, scope, id, revision).await?,
        ["panel", "edit", id] => edit(roles, ctx, scope, id).await?,
        ["panel", "delete", id, revision] => delete_review(roles, ctx, scope, id, revision).await?,
        ["panel", "remove", id, revision] => remove(roles, ctx, scope, id, revision).await?,
        _ => session::stale(),
    };
    Ok(reply)
}

async fn take_draft(roles: &Roles, scope: &Scope, nonce: &str) -> Option<Draft> {
    roles.panel_pending.take(scope, nonce).await
}

async fn keep_draft(roles: &Roles, scope: &Scope, ctx: &Context, draft: &Draft) -> bool {
    roles.panel_pending.offer(scope, ctx, draft.clone()).await
}

fn mode_name(mode: &str) -> Option<PanelMode> {
    match mode {
        "toggle" => Some(PanelMode::Toggle),
        "select" => Some(PanelMode::Select),
        "exclusive" => Some(PanelMode::Exclusive),
        _ => None,
    }
}

async fn home(roles: &Roles, ctx: &Context, scope: &Scope) -> Result<Reply> {
    let store = PanelStore(roles.pool.clone());
    let panels = store.list(&scope.server).await?;
    let mut card = Card::new()
        .title(tr("Public role panels", "Pannelli pubblici dei ruoli"))
        .text(tr(
            "Publish persistent messages where members choose roles themselves. Panels can use toggle buttons, a multi-select menu or one exclusive group.",
            "Pubblica messaggi persistenti dove i membri scelgono i ruoli da soli. Puoi usare pulsanti, un menu multiplo o un gruppo esclusivo.",
        ));
    let mut choices = Vec::new();
    for panel in panels.iter().take(20) {
        card = card.field(
            format!("{} · {}", panel.title, panel.state.label()),
            panel.mode.label().to_string(),
        );
        choices.push(
            MenuChoice::new(
                panel.id.clone(),
                panel.title.chars().take(45).collect::<String>(),
            )
            .expect("panel choice"),
        );
    }
    if panels.is_empty() {
        card = card.field(
            tr("No panels yet", "Nessun pannello"),
            tr(
                "Create a panel, review each role risk and publish it in a channel.",
                "Crea un pannello, verifica il rischio dei ruoli e pubblicalo in un canale.",
            ),
        );
    }
    let card = ui::illustrated(card, roles.settings.roles_art.as_deref())
        .expect("validated roles picture");
    let mut reply = ui::private(card).with_button(ui::primary(
        "roles:panel:new",
        tr("New role panel", "Nuovo pannello ruoli"),
    ));
    if !choices.is_empty() {
        reply = reply.with_menu(
            Menu::new(
                ui::component("roles:panel:open-menu"),
                Some(tr("Open a panel", "Apri un pannello").into()),
                choices,
            )
            .expect("panel list"),
        );
    }
    reply = reply
        .with_button(ui::button(
            "roles:settings",
            tr("Role settings", "Gestione ruoli"),
        ))
        .with_button(ui::button("open-setup", tr("Setup", "Configurazione")));
    Ok(roles.settings.navigation.private_page(ctx, reply))
}

async fn start(roles: &Roles, ctx: &Context, scope: &Scope, draft: Option<Draft>) -> Result<Reply> {
    let count = PanelStore(roles.pool.clone()).count(&scope.server).await?;
    if draft.is_none() && count >= MAX_PANELS_PER_SERVER {
        return Ok(ui::note(
            tr("Panel limit", "Limite pannelli"),
            tr(
                "A server can have at most 50 role panels.",
                "Un server può avere al massimo 50 pannelli ruoli.",
            ),
        )
        .with_button(ui::button(
            "roles:panel",
            tr("Public panels", "Pannelli pubblici"),
        )));
    }
    let nonce = ctx.interaction_id().as_str().to_owned();
    let draft = draft.unwrap_or_else(|| Draft::new(scope, nonce.clone()));
    if !roles.panel_pending.offer(scope, ctx, draft).await {
        return Ok(session::stale());
    }
    Ok(mode_picker(roles, ctx, &nonce))
}

fn mode_picker(roles: &Roles, ctx: &Context, nonce: &str) -> Reply {
    let reply = ui::scene(
        tr("Choose the panel mode", "Scegli la modalità"),
        tr(
            "Toggle buttons act independently. Multi-select makes the member match the selected set. Exclusive keeps only one role in the panel.",
            "I pulsanti agiscono separatamente. La selezione multipla allinea i ruoli alla scelta. Il gruppo esclusivo ne conserva uno solo.",
        ),
        roles.settings.roles_art.as_deref(),
    )
    .with_button(ui::button(
        &format!("roles:panel:mode:{nonce}:toggle"),
        tr("Toggle buttons", "Pulsanti attiva/disattiva"),
    ))
    .with_button(ui::button(
        &format!("roles:panel:mode:{nonce}:select"),
        tr("Multi-select menu", "Menu a selezione multipla"),
    ))
    .with_button(ui::button(
        &format!("roles:panel:mode:{nonce}:exclusive"),
        tr("Exclusive group", "Gruppo esclusivo"),
    ))
    .with_button(ui::button("roles:panel", tr("Cancel", "Annulla")));
    roles.settings.navigation.private_page(ctx, reply)
}

async fn choose_mode(
    roles: &Roles,
    ctx: &Context,
    scope: &Scope,
    nonce: &str,
    mode: &str,
) -> Result<Reply> {
    let Some(mut draft) = take_draft(roles, scope, nonce).await else {
        return Ok(session::stale());
    };
    let Some(mode) = mode_name(mode) else {
        return Ok(session::stale());
    };
    draft.mode = mode;
    if !keep_draft(roles, scope, ctx, &draft).await {
        return Ok(session::stale());
    }
    if draft.items.is_empty() {
        role_picker(roles, ctx, scope, &draft, 0).await
    } else {
        Ok(role_review(roles, ctx, scope, &draft, None))
    }
}

async fn eligible_roles(
    roles: &Roles,
    scope: &Scope,
    draft: &Draft,
) -> Result<Vec<(MatadorId, String)>> {
    let Some(server) = roles.settings.admins.directory.server(&scope.server) else {
        return Ok(Vec::new());
    };
    let Some(bot) = roles.settings.admins.directory.bot_id() else {
        return Ok(Vec::new());
    };
    let mut rows = Vec::new();
    for role in server.roles().into_iter().flat_map(|roles| roles.keys()) {
        if draft.items.iter().any(|item| item.role == *role)
            || !assignable(scope, &server, &bot, role)
            || RoleRisk::inspect(&server, role).is_none()
            || operationally_reserved(&roles.pool, &scope.server, role).await?
        {
            continue;
        }
        if let Some(name) = server.role_name(role) {
            rows.push((role.clone(), name.to_owned()));
        }
    }
    rows.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.as_str().cmp(b.0.as_str())));
    Ok(rows)
}

async fn role_picker(
    roles: &Roles,
    ctx: &Context,
    scope: &Scope,
    draft: &Draft,
    page: usize,
) -> Result<Reply> {
    const PAGE_SIZE: usize = 20;
    if draft.items.len() >= MAX_ROLES_PER_PANEL {
        return Ok(role_review(roles, ctx, scope, draft, None));
    }
    let rows = eligible_roles(roles, scope, draft).await?;
    if rows.is_empty() {
        return Ok(ui::note(
            tr("No roles available", "Nessun ruolo disponibile"),
            tr(
                "Create assignable roles in Matador first. Verification, ticket staff, automatic and structurally unavailable roles are excluded.",
                "Crea prima ruoli assegnabili su Matador. Sono esclusi verifica, staff ticket, ruoli automatici e ruoli non assegnabili.",
            ),
        )
        .with_button(ui::button(
            "roles:panel",
            tr("Public panels", "Pannelli pubblici"),
        )));
    }
    let pages = rows.len().div_ceil(PAGE_SIZE);
    let page = page.min(pages - 1);
    let start = page * PAGE_SIZE;
    let choices = rows
        .iter()
        .skip(start)
        .take(PAGE_SIZE)
        .map(|(role, name)| {
            MenuChoice::new(
                role.as_str(),
                format!(
                    "{} · {}",
                    session::display(name).chars().take(35).collect::<String>(),
                    role
                ),
            )
            .expect("panel role choice")
        })
        .collect::<Vec<_>>();
    let nonce = ctx.interaction_id();
    let menu = Menu::new(
        ui::component(&format!("roles:panel:roles:{nonce}")),
        Some(tr("Add one role", "Aggiungi un ruolo").into()),
        choices,
    )
    .expect("panel role picker");
    let mut reply = ui::scene(
        tr("Choose the panel roles", "Scegli i ruoli del pannello"),
        tr(
            "Add roles one at a time. The review will name dangerous permissions and channel overwrites before publication.",
            "Aggiungi i ruoli uno alla volta. La revisione indicherà permessi pericolosi ed eccezioni dei canali prima della pubblicazione.",
        ),
        roles.settings.roles_art.as_deref(),
    )
    .with_menu(menu);
    if pages > 1 {
        if page > 0 {
            reply = reply.with_button(ui::button(
                &format!("roles:panel:roles-page:{nonce}:{}", page - 1),
                tr("Previous", "Precedente"),
            ));
        }
        if page + 1 < pages {
            reply = reply.with_button(ui::button(
                &format!("roles:panel:roles-page:{nonce}:{}", page + 1),
                tr("Next", "Avanti"),
            ));
        }
    }
    reply = reply.with_button(ui::button("roles:panel", tr("Cancel", "Annulla")));
    Ok(roles.settings.navigation.private_page(ctx, reply))
}

async fn role_page(
    roles: &Roles,
    ctx: &Context,
    scope: &Scope,
    nonce: &str,
    page: &str,
) -> Result<Reply> {
    let Some(draft) = take_draft(roles, scope, nonce).await else {
        return Ok(session::stale());
    };
    let Ok(page) = page.parse::<usize>() else {
        return Ok(session::stale());
    };
    if !keep_draft(roles, scope, ctx, &draft).await {
        return Ok(session::stale());
    }
    role_picker(roles, ctx, scope, &draft, page).await
}

fn role_review(
    roles: &Roles,
    ctx: &Context,
    _scope: &Scope,
    draft: &Draft,
    error: Option<&str>,
) -> Reply {
    let mut card = Card::new()
        .title(tr("Panel roles", "Ruoli del pannello"))
        .text(error.unwrap_or(match draft.mode {
            PanelMode::Toggle => tr(
                "Each button will add or remove its own role.",
                "Ogni pulsante aggiungerà o rimuoverà il proprio ruolo.",
            ),
            PanelMode::Select => tr(
                "The member's panel roles will match the submitted selection.",
                "I ruoli del membro corrisponderanno alla selezione inviata.",
            ),
            PanelMode::Exclusive => tr(
                "Choosing one role removes the other roles in this panel.",
                "Scegliendo un ruolo verranno rimossi gli altri del pannello.",
            ),
        }));
    for item in &draft.items {
        card = card.field(session::display(&item.label), item.role.to_string());
    }
    let nonce = ctx.interaction_id();
    let card = ui::illustrated(card, roles.settings.roles_art.as_deref())
        .expect("validated roles picture");
    let mut reply = ui::private(card);
    if draft.items.len() < MAX_ROLES_PER_PANEL {
        reply = reply.with_button(ui::button(
            &format!("roles:panel:add:{nonce}"),
            tr("Add another role", "Aggiungi un altro ruolo"),
        ));
    }
    if !draft.items.is_empty() {
        let choices = draft
            .items
            .iter()
            .map(|item| {
                MenuChoice::new(
                    item.role.as_str(),
                    item.label.chars().take(45).collect::<String>(),
                )
                .expect("removable role")
            })
            .collect();
        reply = reply.with_menu(
            Menu::new(
                ui::component(&format!("roles:panel:remove-menu:{nonce}")),
                Some(tr("Remove a role", "Rimuovi un ruolo").into()),
                choices,
            )
            .expect("remove role menu"),
        );
    }
    reply = reply
        .with_button(ui::primary(
            &format!("roles:panel:content:{nonce}"),
            tr("Continue", "Continua"),
        ))
        .with_button(ui::button("roles:panel", tr("Cancel", "Annulla")));
    roles.settings.navigation.private_page(ctx, reply)
}

async fn add_role(roles: &Roles, ctx: &Context, scope: &Scope, nonce: &str) -> Result<Reply> {
    let Some(draft) = take_draft(roles, scope, nonce).await else {
        return Ok(session::stale());
    };
    if !keep_draft(roles, scope, ctx, &draft).await {
        return Ok(session::stale());
    }
    role_picker(roles, ctx, scope, &draft, 0).await
}

async fn menu(roles: &Roles, ctx: &Context, scope: &Scope, args: &[&str]) -> Result<Reply> {
    match args {
        ["panel", "open-menu"] => {
            let Some(id) = ctx.values().first() else {
                return Ok(session::stale());
            };
            detail(roles, ctx, scope, id).await
        }
        ["panel", "roles", nonce] => {
            let Some(mut draft) = take_draft(roles, scope, nonce).await else {
                return Ok(session::stale());
            };
            let Some(choice) = ctx.values().first() else {
                return Ok(session::stale());
            };
            let Ok(role) = MatadorId::parse(choice) else {
                return Ok(session::stale());
            };
            let Some(server) = roles.settings.admins.directory.server(&scope.server) else {
                return Ok(session::stale());
            };
            let Some(risk) = RoleRisk::inspect(&server, &role) else {
                return Ok(session::stale());
            };
            let Some(name) = server.role_name(&role) else {
                return Ok(session::stale());
            };
            if draft.items.iter().any(|item| item.role == role)
                || operationally_reserved(&roles.pool, &scope.server, &role).await?
            {
                return Ok(session::stale());
            }
            draft.items.push(PanelItem {
                role,
                label: session::display(name).chars().take(45).collect(),
                risk,
                position: draft.items.len() as i64,
            });
            if !keep_draft(roles, scope, ctx, &draft).await {
                return Ok(session::stale());
            }
            Ok(role_review(roles, ctx, scope, &draft, None))
        }
        ["panel", "remove-menu", nonce] => {
            let Some(mut draft) = take_draft(roles, scope, nonce).await else {
                return Ok(session::stale());
            };
            let Some(choice) = ctx.values().first() else {
                return Ok(session::stale());
            };
            draft.items.retain(|item| item.role.as_str() != choice);
            for (position, item) in draft.items.iter_mut().enumerate() {
                item.position = position as i64;
            }
            if !keep_draft(roles, scope, ctx, &draft).await {
                return Ok(session::stale());
            }
            Ok(role_review(roles, ctx, scope, &draft, None))
        }
        ["panel", "channel-menu", nonce] => choose_channel(roles, ctx, scope, nonce).await,
        _ => Ok(session::stale()),
    }
}

async fn content_form(roles: &Roles, ctx: &Context, scope: &Scope, nonce: &str) -> Result<Reply> {
    let Some(draft) = take_draft(roles, scope, nonce).await else {
        return Ok(session::stale());
    };
    if draft.items.is_empty() {
        return Ok(session::stale());
    }
    if !keep_draft(roles, scope, ctx, &draft).await {
        return Ok(session::stale());
    }
    let id = ctx.interaction_id();
    let form = Form::new(
        ui::component(&format!("roles:panel:form:{id}")),
        tr("Role panel", "Pannello ruoli"),
        vec![
            FormField::new(
                ui::component("title"),
                tr("Title (1-80 characters)", "Titolo (1-80 caratteri)"),
                false,
            )
            .expect("panel title field"),
            FormField::new(
                ui::component("body"),
                tr(
                    "Text (1-1000 characters, no @)",
                    "Testo (1-1000 caratteri, senza @)",
                ),
                true,
            )
            .expect("panel body field"),
        ],
    )
    .expect("role panel form");
    Ok(Reply::default().with_form(form))
}

fn valid_panel_text(title: &str, body: &str) -> bool {
    (1..=80).contains(&title.chars().count())
        && (1..=1000).contains(&body.chars().count())
        && !title.contains('@')
        && !body.contains('@')
        && title.chars().all(|c| !c.is_control())
        && body.chars().all(|c| !c.is_control() || c == '\n')
}

async fn form_error(
    roles: &Roles,
    ctx: &Context,
    scope: &Scope,
    draft: Draft,
    message: &'static str,
) -> Result<Reply> {
    if !keep_draft(roles, scope, ctx, &draft).await {
        return Ok(session::stale());
    }
    Ok(role_review(roles, ctx, scope, &draft, Some(message)))
}

async fn form(roles: &Roles, ctx: &Context, scope: &Scope, args: &[&str]) -> Result<Reply> {
    match args {
        ["panel", "form", nonce] => content_submit(roles, ctx, scope, nonce).await,
        ["panel", "labels", nonce] => labels_submit(roles, ctx, scope, nonce).await,
        ["panel", "color", nonce] => panel_color_submit(roles, ctx, scope, nonce).await,
        ["panel", "picture", nonce] => panel_picture_submit(roles, ctx, scope, nonce).await,
        _ => Ok(session::stale()),
    }
}

async fn content_submit(roles: &Roles, ctx: &Context, scope: &Scope, nonce: &str) -> Result<Reply> {
    let Some(mut draft) = take_draft(roles, scope, nonce).await else {
        return Ok(session::stale());
    };
    let title = ctx.text_option("title").unwrap_or_default().trim();
    let body = ctx
        .text_option("body")
        .unwrap_or_default()
        .trim()
        .replace("\r\n", "\n");
    if !valid_panel_text(title, &body) {
        return form_error(
            roles,
            ctx,
            scope,
            draft,
            tr(
                "Check the title and text: use 1-80 and 1-1000 characters, without @.",
                "Controlla titolo e testo: usa 1-80 e 1-1000 caratteri, senza @.",
            ),
        )
        .await;
    }
    draft.title = title.into();
    draft.body = body;
    if !keep_draft(roles, scope, ctx, &draft).await {
        return Ok(session::stale());
    }
    Ok(risk_review(roles, ctx, scope, &draft, false, None))
}

async fn risk_error(
    roles: &Roles,
    ctx: &Context,
    scope: &Scope,
    draft: Draft,
    message: &'static str,
) -> Result<Reply> {
    let second = draft.risks_confirmed;
    if !keep_draft(roles, scope, ctx, &draft).await {
        return Ok(session::stale());
    }
    Ok(risk_review(
        roles,
        ctx,
        scope,
        &draft,
        second,
        Some(message),
    ))
}

async fn labels_form(roles: &Roles, ctx: &Context, scope: &Scope, nonce: &str) -> Result<Reply> {
    let Some(draft) = take_draft(roles, scope, nonce).await else {
        return Ok(session::stale());
    };
    if draft.items.is_empty() || !keep_draft(roles, scope, ctx, &draft).await {
        return Ok(session::stale());
    }
    let field = FormField::new(
        ui::component("value"),
        tr(
            "One label per role, or default",
            "Una etichetta per ruolo, oppure default",
        ),
        true,
    )
    .expect("panel labels field");
    let form = Form::new(
        ui::component(&format!("roles:panel:labels:{}", ctx.interaction_id())),
        tr("Custom role labels", "Etichette personalizzate"),
        vec![field],
    )
    .expect("panel labels form");
    Ok(Reply::default().with_form(form))
}

async fn panel_color_form(
    roles: &Roles,
    ctx: &Context,
    scope: &Scope,
    nonce: &str,
) -> Result<Reply> {
    let Some(draft) = take_draft(roles, scope, nonce).await else {
        return Ok(session::stale());
    };
    if !keep_draft(roles, scope, ctx, &draft).await {
        return Ok(session::stale());
    }
    let field = FormField::new(
        ui::component("value"),
        tr(
            "Hex color #RRGGBB or none",
            "Colore esadecimale #RRGGBB oppure none",
        ),
        false,
    )
    .expect("panel color field");
    let form = Form::new(
        ui::component(&format!("roles:panel:color:{}", ctx.interaction_id())),
        tr("Card color", "Colore della scheda"),
        vec![field],
    )
    .expect("panel color form");
    Ok(Reply::default().with_form(form))
}

async fn panel_picture_form(
    roles: &Roles,
    ctx: &Context,
    scope: &Scope,
    nonce: &str,
) -> Result<Reply> {
    let Some(draft) = take_draft(roles, scope, nonce).await else {
        return Ok(session::stale());
    };
    if !keep_draft(roles, scope, ctx, &draft).await {
        return Ok(session::stale());
    }
    let field = FormField::new(
        ui::component("picture"),
        tr(
            "Matador image/GIF key or link, or none",
            "Chiave o link immagine/GIF Matador, oppure none",
        ),
        false,
    )
    .expect("panel picture field");
    let form = Form::new(
        ui::component(&format!("roles:panel:picture:{}", ctx.interaction_id())),
        tr("Role panel image", "Immagine del pannello ruoli"),
        vec![field],
    )
    .expect("panel picture form");
    Ok(Reply::default().with_form(form))
}

async fn labels_submit(roles: &Roles, ctx: &Context, scope: &Scope, nonce: &str) -> Result<Reply> {
    let Some(mut draft) = take_draft(roles, scope, nonce).await else {
        return Ok(session::stale());
    };
    let input = ctx
        .text_option("value")
        .unwrap_or_default()
        .trim()
        .replace("\r\n", "\n");
    if !input.is_empty() {
        if ui::is_default_keyword(&input) {
            let Some(server) = roles.settings.admins.directory.server(&scope.server) else {
                return Ok(session::stale());
            };
            for item in &mut draft.items {
                let Some(name) = server.role_name(&item.role) else {
                    return Ok(session::stale());
                };
                item.label = session::display(name).chars().take(45).collect();
            }
        } else {
            let lines = input.lines().map(str::trim).collect::<Vec<_>>();
            if lines.len() != draft.items.len()
                || lines.iter().any(|label| {
                    label.is_empty()
                        || label.chars().count() > 45
                        || label.contains('@')
                        || label.chars().any(char::is_control)
                })
            {
                return risk_error(
                    roles,
                    ctx,
                    scope,
                    draft,
                    tr(
                        "Check the labels: provide exactly one safe label per role, or use default.",
                        "Controlla le etichette: inserisci esattamente una etichetta sicura per ruolo oppure usa default.",
                    ),
                )
                .await;
            }
            for (item, label) in draft.items.iter_mut().zip(lines) {
                item.label = session::display(label);
            }
        }
    }
    let second = draft.risks_confirmed;
    if !keep_draft(roles, scope, ctx, &draft).await {
        return Ok(session::stale());
    }
    Ok(risk_review(roles, ctx, scope, &draft, second, None))
}

async fn panel_color_submit(
    roles: &Roles,
    ctx: &Context,
    scope: &Scope,
    nonce: &str,
) -> Result<Reply> {
    let Some(mut draft) = take_draft(roles, scope, nonce).await else {
        return Ok(session::stale());
    };
    let value = ctx.text_option("value").unwrap_or_default().trim();
    let color = if ui::is_none_keyword(value) {
        None
    } else if CardColor::parse(value).is_ok() {
        Some(value.to_ascii_lowercase())
    } else {
        return risk_error(
            roles,
            ctx,
            scope,
            draft,
            tr(
                "Check the color: use a hex color such as #8a7cff or none.",
                "Controlla il colore: usa un valore esadecimale come #8a7cff oppure none.",
            ),
        )
        .await;
    };
    draft.color = color;
    let second = draft.risks_confirmed;
    if !keep_draft(roles, scope, ctx, &draft).await {
        return Ok(session::stale());
    }
    Ok(risk_review(roles, ctx, scope, &draft, second, None))
}

async fn panel_picture_submit(
    roles: &Roles,
    ctx: &Context,
    scope: &Scope,
    nonce: &str,
) -> Result<Reply> {
    let Some(mut draft) = take_draft(roles, scope, nonce).await else {
        return Ok(session::stale());
    };
    let value = ctx.text_option("picture").unwrap_or_default().trim();
    let picture = if ui::is_none_keyword(value) {
        None
    } else {
        match artwork::media_key(value) {
            Some(key) => Some(key),
            None => {
                return risk_error(roles, ctx, scope, draft, ui::invalid_image()).await;
            }
        }
    };
    draft.picture = picture;
    let second = draft.risks_confirmed;
    if !keep_draft(roles, scope, ctx, &draft).await {
        return Ok(session::stale());
    }
    Ok(risk_review(roles, ctx, scope, &draft, second, None))
}

fn risk_text(item: &PanelItem) -> String {
    let mut parts = item.risk.critical_powers();
    if !item.risk.overwrites.is_empty() {
        parts.push(tr(
            "Direct channel overwrites",
            "Eccezioni dirette nei canali",
        ));
    }
    if parts.is_empty() {
        tr("Standard self-service role", "Ruolo self-service standard").into()
    } else if item.risk.overwrites.is_empty() {
        parts.join(", ")
    } else {
        format!(
            "{} · {} {}",
            parts.join(", "),
            item.risk.overwrites.len(),
            if item.risk.overwrites.len() == 1 {
                tr("channel overwrite", "eccezione di canale")
            } else {
                tr("channel overwrites", "eccezioni di canale")
            }
        )
    }
}

fn risk_review(
    roles: &Roles,
    ctx: &Context,
    scope: &Scope,
    draft: &Draft,
    second: bool,
    error: Option<&str>,
) -> Reply {
    let critical = draft.items.iter().any(|item| item.risk.critical());
    let mut card = Card::new()
        .title(if critical {
            tr("Review role risks", "Verifica i rischi dei ruoli")
        } else {
            tr("Review role panel", "Verifica il pannello ruoli")
        })
        .text(if let Some(error) = error {
            error
        } else if critical && !second {
            tr(
                "Some selected roles carry administrative, moderation, invitation or channel-specific power. Members will be able to grant themselves these roles without another confirmation.",
                "Alcuni ruoli selezionati hanno poteri amministrativi, di moderazione, inviti o accessi specifici ai canali. I membri potranno assegnarseli senza un'altra conferma.",
            )
        } else {
            tr(
                "Check the roles and labels before choosing the publication channel. Appearance controls are optional.",
                "Controlla ruoli ed etichette prima di scegliere il canale di pubblicazione. I controlli dell'aspetto sono facoltativi.",
            )
        });
    for item in &draft.items {
        card = card.field(session::display(&item.label), risk_text(item));
    }
    if let Some(picture) = &draft.picture {
        card = card.picture(picture).expect("validated panel picture");
    }
    if let Some(color) = &draft.color {
        card = card.color(color).expect("validated panel color");
    }
    let nonce = ctx.interaction_id();
    let mut reply = ui::private(card);
    if critical && !second {
        reply = reply.with_button(ui::primary(
            &format!("roles:panel:ack1:{nonce}"),
            tr("I understand the risks", "Comprendo i rischi"),
        ));
    }
    let reply = reply
        .with_button(ui::button(
            &format!("roles:panel:labels-form:{nonce}"),
            tr("Custom labels", "Etichette personalizzate"),
        ))
        .with_button(ui::button(
            &format!("roles:panel:color-form:{nonce}"),
            tr("Card color", "Colore della scheda"),
        ))
        .with_button(ui::button(
            &format!("roles:panel:picture-form:{nonce}"),
            tr("Image", "Immagine"),
        ))
        .with_button(ui::button("roles:panel", tr("Cancel", "Annulla")));
    let reply = if critical && !second {
        reply
    } else {
        channel_menu_reply(roles, ctx, scope, reply)
    };
    roles.settings.navigation.private_page(ctx, reply)
}

async fn acknowledge(
    roles: &Roles,
    ctx: &Context,
    scope: &Scope,
    nonce: &str,
    step: u8,
) -> Result<Reply> {
    let Some(mut draft) = take_draft(roles, scope, nonce).await else {
        return Ok(session::stale());
    };
    if step != 1 {
        draft.risks_confirmed = true;
    }
    if !keep_draft(roles, scope, ctx, &draft).await {
        return Ok(session::stale());
    }
    if step == 1 {
        let mut card = Card::new()
            .title(tr("Final dangerous-role confirmation", "Conferma finale dei ruoli pericolosi"))
            .text(tr(
                "This panel can change member power immediately. Confirm only if every listed permission and channel overwrite is intentional.",
                "Questo pannello può cambiare immediatamente i poteri dei membri. Conferma solo se ogni permesso ed eccezione elencata è intenzionale.",
            ));
        for item in draft.items.iter().filter(|item| item.risk.critical()) {
            card = card.field(session::display(&item.label), risk_text(item));
        }
        let id = ctx.interaction_id();
        return Ok(roles.settings.navigation.private_page(
            ctx,
            ui::private(card)
                .with_button(ui::primary(
                    &format!("roles:panel:ack2:{id}"),
                    tr("Confirm dangerous roles", "Conferma ruoli pericolosi"),
                ))
                .with_button(ui::button("roles:panel", tr("Cancel", "Annulla"))),
        ));
    }
    Ok(risk_review(roles, ctx, scope, &draft, true, None))
}

fn channel_menu_reply(roles: &Roles, ctx: &Context, scope: &Scope, reply: Reply) -> Reply {
    let Some(server) = roles.settings.admins.directory.server(&scope.server) else {
        return reply;
    };
    let mut channels = server
        .text_channels()
        .iter()
        .map(|(id, name)| (id.clone(), name.clone()))
        .collect::<Vec<_>>();
    channels.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.as_str().cmp(b.0.as_str())));
    let choices = channels
        .into_iter()
        .take(25)
        .map(|(id, name)| {
            MenuChoice::new(
                id.as_str(),
                format!(
                    "#{}",
                    session::display(&name).chars().take(45).collect::<String>()
                ),
            )
            .expect("role panel channel choice")
        })
        .collect::<Vec<_>>();
    let Ok(menu) = Menu::new(
        ui::component(&format!(
            "roles:panel:channel-menu:{}",
            ctx.interaction_id()
        )),
        Some(tr("Publication channel", "Canale di pubblicazione").into()),
        choices,
    ) else {
        return reply;
    };
    reply.with_menu(menu)
}

async fn choose_channel(roles: &Roles, ctx: &Context, scope: &Scope, nonce: &str) -> Result<Reply> {
    let Some(mut draft) = take_draft(roles, scope, nonce).await else {
        return Ok(session::stale());
    };
    let Some(choice) = ctx.values().first() else {
        return Ok(session::stale());
    };
    let Ok(channel) = MatadorId::parse(choice) else {
        return Ok(session::stale());
    };
    let exists = roles
        .settings
        .admins
        .directory
        .server(&scope.server)
        .is_some_and(|server| server.text_channels().contains_key(&channel));
    if !exists {
        return Ok(session::stale());
    }
    if draft.editing_revision.is_some()
        && draft
            .original_channel
            .as_ref()
            .is_some_and(|original| original != &channel)
    {
        return Ok(ui::note(
            tr("Channel cannot move", "Il canale non può cambiare"),
            tr(
                "Editing keeps the existing public message in its channel. Delete the panel and publish a new one to move it.",
                "La modifica conserva il messaggio pubblico nel suo canale. Elimina il pannello e pubblicane uno nuovo per spostarlo.",
            ),
        )
        .with_button(ui::button(
            "roles:panel",
            tr("Public panels", "Pannelli pubblici"),
        )));
    }
    draft.channel = channel;
    if !keep_draft(roles, scope, ctx, &draft).await {
        return Ok(session::stale());
    }
    let mut card = Card::new()
        .title(tr("Publish role panel", "Pubblica il pannello ruoli"))
        .text(tr(
            "The configuration is saved before publication. If the message receipt is lost, Quesadilla will not publish a duplicate automatically.",
            "La configurazione viene salvata prima della pubblicazione. Se la ricevuta si perde, Quesadilla non pubblicherà automaticamente un duplicato.",
        ))
        .field(tr("Mode", "Modalità"), draft.mode.label())
        .field(tr("Roles", "Ruoli"), draft.items.len().to_string());
    if let Some(name) = roles
        .settings
        .admins
        .directory
        .server(&scope.server)
        .and_then(|server| server.text_channels().get(&draft.channel).cloned())
    {
        let name = &name;
        card = card.field(
            tr("Channel", "Canale"),
            format!("#{}", session::display(name)),
        );
    }
    let id = ctx.interaction_id();
    let card = ui::illustrated(card, roles.settings.channel_art.as_deref())
        .expect("validated channel picture");
    Ok(roles.settings.navigation.private_page(
        ctx,
        ui::private(card)
            .with_button(ui::primary(
                &format!("roles:panel:publish:{id}"),
                if draft.editing_revision.is_some() {
                    tr("Save and update panel", "Salva e aggiorna il pannello")
                } else {
                    tr("Publish panel", "Pubblica pannello")
                },
            ))
            .with_button(ui::button("roles:panel", tr("Cancel", "Annulla"))),
    ))
}

async fn validate_items(roles: &Roles, scope: &Scope, items: &[PanelItem]) -> Result<bool> {
    if items.is_empty() || items.len() > MAX_ROLES_PER_PANEL {
        return Ok(false);
    }
    let Some(server) = roles.settings.admins.directory.server(&scope.server) else {
        return Ok(false);
    };
    let Some(bot) = roles.settings.admins.directory.bot_id() else {
        return Ok(false);
    };
    let mut unique = std::collections::HashSet::new();
    for item in items {
        if !unique.insert(item.role.clone())
            || !assignable(scope, &server, &bot, &item.role)
            || RoleRisk::inspect(&server, &item.role).as_ref() != Some(&item.risk)
            || operationally_reserved(&roles.pool, &scope.server, &item.role).await?
        {
            return Ok(false);
        }
    }
    Ok(true)
}

async fn publish(roles: &Roles, ctx: &Context, scope: &Scope, nonce: &str) -> Result<Reply> {
    let Some(draft) = take_draft(roles, scope, nonce).await else {
        return Ok(session::stale());
    };
    if !validate_items(roles, scope, &draft.items).await? {
        return Ok(ui::note(
            tr("Panel needs review", "Pannello da verificare"),
            tr(
                "A role or permission changed during configuration. Start the panel review again.",
                "Un ruolo o un permesso è cambiato durante la configurazione. Ricomincia la revisione del pannello.",
            ),
        )
        .with_button(ui::button(
            "roles:panel",
            tr("Public panels", "Pannelli pubblici"),
        )));
    }
    let now = session::now();
    let store = PanelStore(roles.pool.clone());
    let editing = draft.editing_revision.is_some();
    let revision = draft.editing_revision.map_or(1, |revision| revision + 1);
    let (panel, items) = draft.materialize(scope, revision);
    let saved = if let Some(expected) = draft.editing_revision {
        store.replace(&panel, &items, expected, now).await?
    } else {
        if store.count(&scope.server).await? >= MAX_PANELS_PER_SERVER {
            return Ok(ui::note(
                tr("Panel limit", "Limite pannelli"),
                tr(
                    "A server can have at most 50 role panels.",
                    "Un server può avere al massimo 50 pannelli ruoli.",
                ),
            ));
        }
        store.create(&panel, &items, now).await?
    };
    if !saved {
        return Ok(session::stale());
    }
    let outcome = if draft.existing_state == Some(PanelState::Uncertain) && panel.message.is_none()
    {
        store.set_state(&panel, PanelState::Uncertain, now).await?;
        PublishOutcome::Uncertain
    } else {
        publish_or_update(roles, &panel, &items).await?
    };
    let text = match outcome {
        PublishOutcome::Active => tr(
            "The public role panel is active.",
            "Il pannello pubblico dei ruoli è attivo.",
        ),
        PublishOutcome::Paused => tr(
            "Matador refused the publication. The configuration is saved and paused.",
            "Matador ha rifiutato la pubblicazione. La configurazione è salvata e in pausa.",
        ),
        PublishOutcome::Uncertain => tr(
            "The write was not confirmed. Check the channel before using repair; no duplicate will be published automatically.",
            "La scrittura non è stata confermata. Controlla il canale prima della riparazione; nessun duplicato sarà pubblicato automaticamente.",
        ),
    };
    let title = if editing {
        tr(
            "Role panel update finished",
            "Aggiornamento del pannello completato",
        )
    } else {
        tr(
            "Role panel publication finished",
            "Pubblicazione del pannello completata",
        )
    };
    Ok(roles.settings.navigation.private_page(
        ctx,
        ui::note(title, text).with_button(ui::button(
            &format!("roles:panel:open:{}", panel.id),
            tr("Open panel settings", "Apri gestione pannello"),
        )),
    ))
}

pub(super) enum PublishOutcome {
    Active,
    Paused,
    Uncertain,
}

pub(super) async fn publish_or_update(
    roles: &Roles,
    panel: &RolePanel,
    items: &[PanelItem],
) -> Result<PublishOutcome> {
    let Ok(payload) = payload(panel, items) else {
        return Ok(PublishOutcome::Paused);
    };
    let now = session::now();
    let store = PanelStore(roles.pool.clone());
    if let Some(message) = &panel.message {
        let write = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            roles
                .client
                .channel(&panel.channel)
                .edit_message(message, &payload),
        )
        .await;
        return Ok(match write {
            Ok(Ok(_)) => {
                store.attach_message(panel, message, now).await?;
                PublishOutcome::Active
            }
            Ok(Err(torero::Error::MatadorApi {
                status: 403 | 404, ..
            })) => PublishOutcome::Paused,
            _ => {
                store.set_state(panel, PanelState::Uncertain, now).await?;
                PublishOutcome::Uncertain
            }
        });
    }
    let write = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        roles.client.channel(&panel.channel).send(&payload),
    )
    .await;
    Ok(match write {
        Ok(Ok(Some(receipt))) => {
            store.attach_message(panel, &receipt.id, now).await?;
            PublishOutcome::Active
        }
        Ok(Ok(None)) => {
            store.set_state(panel, PanelState::Uncertain, now).await?;
            PublishOutcome::Uncertain
        }
        Ok(Err(torero::Error::MatadorApi {
            status: 403 | 404, ..
        })) => PublishOutcome::Paused,
        _ => {
            store.set_state(panel, PanelState::Uncertain, now).await?;
            PublishOutcome::Uncertain
        }
    })
}

async fn load_panel(
    roles: &Roles,
    scope: &Scope,
    id: &str,
) -> Result<Option<(RolePanel, Vec<PanelItem>)>> {
    PanelStore(roles.pool.clone()).get(&scope.server, id).await
}

async fn detail(roles: &Roles, ctx: &Context, scope: &Scope, id: &str) -> Result<Reply> {
    let Some((panel, items)) = load_panel(roles, scope, id).await? else {
        return Ok(session::stale());
    };
    let mut card = Card::new()
        .title(&panel.title)
        .text(&panel.body)
        .field(tr("Status", "Stato"), panel.state.label())
        .field(tr("Mode", "Modalità"), panel.mode.label())
        .field(tr("Revision", "Revisione"), panel.revision.to_string());
    for item in items.iter().take(8) {
        card = card.field(session::display(&item.label), risk_text(item));
    }
    if items.len() > 8 {
        card = card.footer(format!("+{} {}", items.len() - 8, tr("Roles", "Ruoli")));
    }
    let card = ui::illustrated(
        card,
        panel
            .picture
            .as_deref()
            .or(roles.settings.roles_art.as_deref()),
    )
    .expect("validated panel picture");
    let mut reply = ui::private(card);
    if panel.state == PanelState::Active {
        reply = reply.with_button(ui::button(
            &format!("roles:panel:pause:{}:{}", panel.id, panel.revision),
            tr("Pause", "Sospendi"),
        ));
    } else if panel.state == PanelState::Paused {
        reply = reply.with_button(ui::primary(
            &format!("roles:panel:resume:{}:{}", panel.id, panel.revision),
            tr("Resume", "Riprendi"),
        ));
    }
    if matches!(panel.state, PanelState::Paused | PanelState::Uncertain) {
        reply = reply.with_button(ui::button(
            &format!("roles:panel:repair:{}:{}", panel.id, panel.revision),
            if panel.message.is_some() {
                tr("Repair message", "Ripara il messaggio")
            } else {
                tr(
                    "I checked: publish again",
                    "Ho verificato: pubblica di nuovo",
                )
            },
        ));
    }
    reply = reply
        .with_button(ui::button(
            &format!("roles:panel:edit:{}", panel.id),
            tr("Edit", "Modifica"),
        ))
        .with_button(ui::button(
            &format!("roles:panel:delete:{}:{}", panel.id, panel.revision),
            tr("Delete", "Elimina"),
        ))
        .with_button(ui::button(
            "roles:panel",
            tr("Public panels", "Pannelli pubblici"),
        ));
    Ok(roles.settings.navigation.private_page(ctx, reply))
}

async fn pause(
    roles: &Roles,
    ctx: &Context,
    scope: &Scope,
    id: &str,
    revision: &str,
) -> Result<Reply> {
    let Some((panel, _)) = load_panel(roles, scope, id).await? else {
        return Ok(session::stale());
    };
    if revision.parse::<i64>().ok() != Some(panel.revision)
        || !PanelStore(roles.pool.clone())
            .set_state(&panel, PanelState::Paused, session::now())
            .await?
    {
        return Ok(session::stale());
    }
    detail(roles, ctx, scope, id).await
}

async fn resume(
    roles: &Roles,
    ctx: &Context,
    scope: &Scope,
    id: &str,
    revision: &str,
) -> Result<Reply> {
    let Some((panel, items)) = load_panel(roles, scope, id).await? else {
        return Ok(session::stale());
    };
    if revision.parse::<i64>().ok() != Some(panel.revision)
        || panel.message.is_none()
        || !validate_items(roles, scope, &items).await?
        || !PanelStore(roles.pool.clone())
            .set_state(&panel, PanelState::Active, session::now())
            .await?
    {
        return Ok(session::stale());
    }
    detail(roles, ctx, scope, id).await
}

async fn repair(
    roles: &Roles,
    ctx: &Context,
    scope: &Scope,
    id: &str,
    revision: &str,
) -> Result<Reply> {
    let Some((panel, items)) = load_panel(roles, scope, id).await? else {
        return Ok(session::stale());
    };
    if revision.parse::<i64>().ok() != Some(panel.revision)
        || !validate_items(roles, scope, &items).await?
    {
        return Ok(session::stale());
    }
    let outcome = publish_or_update(roles, &panel, &items).await?;
    let text = match outcome {
        PublishOutcome::Active => tr(
            "The panel is active again.",
            "Il pannello è di nuovo attivo.",
        ),
        PublishOutcome::Paused => tr(
            "Matador refused the repair.",
            "Matador ha rifiutato la riparazione.",
        ),
        PublishOutcome::Uncertain => tr(
            "The repair was not confirmed. Check Matador before trying again.",
            "La riparazione non è stata confermata. Controlla Matador prima di riprovare.",
        ),
    };
    Ok(roles.settings.navigation.private_page(
        ctx,
        ui::note(tr("Panel repair", "Riparazione pannello"), text).with_button(ui::button(
            &format!("roles:panel:open:{id}"),
            tr("Open panel settings", "Apri gestione pannello"),
        )),
    ))
}

async fn edit(roles: &Roles, ctx: &Context, scope: &Scope, id: &str) -> Result<Reply> {
    let Some((panel, mut items)) = load_panel(roles, scope, id).await? else {
        return Ok(session::stale());
    };
    if panel.state == PanelState::Removed {
        return Ok(session::stale());
    }
    if let Some(server) = roles.settings.admins.directory.server(&scope.server) {
        for item in &mut items {
            if let Some(risk) = RoleRisk::inspect(&server, &item.role) {
                item.risk = risk;
            }
        }
    }
    start(roles, ctx, scope, Some(Draft::from(&panel, &items))).await
}

async fn delete_review(
    roles: &Roles,
    ctx: &Context,
    scope: &Scope,
    id: &str,
    revision: &str,
) -> Result<Reply> {
    let Some((panel, _)) = load_panel(roles, scope, id).await? else {
        return Ok(session::stale());
    };
    if revision.parse::<i64>().ok() != Some(panel.revision) {
        return Ok(session::stale());
    }
    let card = Card::new()
        .title(tr("Delete role panel", "Elimina il pannello ruoli"))
        .text(tr(
            "Quesadilla will try to delete the public message and then remove this configuration. Members keep roles they already have.",
            "Quesadilla proverà a eliminare il messaggio pubblico e poi rimuoverà questa configurazione. I membri conservano i ruoli già ottenuti.",
        ))
        .field(session::display(&panel.title), panel.mode.label());
    let card = ui::illustrated(card, roles.settings.roles_art.as_deref())
        .expect("validated roles picture");
    Ok(roles.settings.navigation.private_page(
        ctx,
        ui::private(card)
            .with_button(ui::primary(
                &format!("roles:panel:remove:{}:{}", panel.id, panel.revision),
                tr("Confirm deletion", "Conferma eliminazione"),
            ))
            .with_button(ui::button(
                &format!("roles:panel:open:{}", panel.id),
                tr("Cancel", "Annulla"),
            )),
    ))
}

async fn remove(
    roles: &Roles,
    ctx: &Context,
    scope: &Scope,
    id: &str,
    revision: &str,
) -> Result<Reply> {
    let Some((panel, _)) = load_panel(roles, scope, id).await? else {
        return Ok(session::stale());
    };
    if revision.parse::<i64>().ok() != Some(panel.revision) {
        return Ok(session::stale());
    }
    let store = PanelStore(roles.pool.clone());
    if let Some(message) = &panel.message {
        let delete = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            roles.client.delete_message(&panel.channel, message),
        )
        .await;
        match delete {
            Ok(Ok(())) | Ok(Err(torero::Error::MatadorApi { status: 404, .. })) => {
                store.mark_removed(&panel, session::now()).await?;
            }
            _ => {
                store
                    .set_state(&panel, PanelState::Uncertain, session::now())
                    .await?;
                return Ok(ui::note(
                    tr("Deletion not confirmed", "Eliminazione non confermata"),
                    tr(
                        "Check the channel before trying again. The panel is paused for manual verification.",
                        "Controlla il canale prima di riprovare. Il pannello è fermo per verifica manuale.",
                    ),
                )
                .with_button(ui::button(
                    &format!("roles:panel:open:{}", panel.id),
                    tr("Open panel settings", "Apri gestione pannello"),
                )));
            }
        }
    } else {
        store.mark_removed(&panel, session::now()).await?;
    }
    Ok(roles.settings.navigation.private_page(
        ctx,
        ui::note(
            tr("Role panel removed", "Pannello ruoli rimosso"),
            tr(
                "Members keep roles they already have.",
                "I membri conservano i ruoli già ottenuti.",
            ),
        )
        .with_button(ui::button(
            "roles:panel",
            tr("Public panels", "Pannelli pubblici"),
        )),
    ))
}
