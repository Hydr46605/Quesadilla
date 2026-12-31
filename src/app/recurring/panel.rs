use torero::components::{Card, CardColor, Form, FormField, Menu, MenuChoice};
use torero::events::InteractionKind;
use torero::ids::MatadorId;
use torero::{Context, Reply};

use super::{
    MAX_ACTIVE_PER_CHANNEL, MAX_ACTIVE_PER_SERVER, Mention, Post, PostState, Recurring,
    interval_label, post_card, valid_interval, valid_text,
};
use crate::app::language::tr;
use crate::app::session::{self, Scope};
use crate::app::ui;
use crate::config::artwork;

#[derive(Clone)]
pub(super) struct Draft {
    post_id: String,
    editing_revision: Option<i64>,
    channel: MatadorId,
    title: String,
    body: String,
    picture: Option<String>,
    color: Option<String>,
    interval_minutes: i64,
    mention: Mention,
}

impl Draft {
    fn new(scope: &Scope, id: String) -> Self {
        Self {
            post_id: id,
            editing_revision: None,
            channel: scope.channel.clone(),
            title: String::new(),
            body: String::new(),
            picture: None,
            color: None,
            interval_minutes: 60,
            mention: Mention::None,
        }
    }

    fn from(post: &Post) -> Self {
        Self {
            post_id: post.id.clone(),
            editing_revision: Some(post.revision),
            channel: post.channel.clone(),
            title: post.title.clone(),
            body: post.body.clone(),
            picture: post.picture.clone(),
            color: post.color.clone(),
            interval_minutes: post.interval_seconds / 60,
            mention: post.mention.clone(),
        }
    }

    fn post(&self, scope: &Scope, now: i64) -> Post {
        Post {
            server: scope.server.clone(),
            id: self.post_id.clone(),
            channel: self.channel.clone(),
            owner: scope.person.clone(),
            title: self.title.clone(),
            body: self.body.clone(),
            picture: self.picture.clone(),
            color: self.color.clone(),
            mention: self.mention.clone(),
            interval_seconds: self.interval_minutes * 60,
            state: PostState::Active,
            next_at: now + self.interval_minutes * 60,
            lease_id: None,
            lease_until: None,
            last_posted_at: None,
            last_message_id: None,
            revision: self.editing_revision.unwrap_or(0),
        }
    }
}

pub(super) async fn handle(
    recurring: &Recurring,
    ctx: &Context,
    scope: &Scope,
) -> sqlx::Result<Reply> {
    if !recurring.manage_here(ctx, scope) {
        return Ok(session::denied());
    }
    let args = ctx
        .component_argument()
        .unwrap_or_default()
        .split(':')
        .collect::<Vec<_>>();
    if ctx.kind() == Some(InteractionKind::Menu) {
        return menu(recurring, ctx, scope, &args).await;
    }
    if ctx.kind() == Some(InteractionKind::Form) {
        return form(recurring, ctx, scope, &args).await;
    }
    let reply = match args.as_slice() {
        [] | [""] => home(recurring, ctx, scope).await?,
        ["new"] => channel_picker(recurring, ctx, scope, None).await?,
        ["preview", nonce] => preview_page(recurring, ctx, scope, nonce).await?,
        ["color-form", nonce] => color_form(recurring, ctx, scope, nonce).await?,
        ["picture-form", nonce] => picture_form(recurring, ctx, scope, nonce).await?,
        ["confirm", nonce] => confirm(recurring, ctx, scope, nonce).await?,
        ["cancel", nonce] => {
            recurring.pending.take(scope, nonce).await;
            recurring.page(
                ctx,
                super::back(ui::note(
                    tr("Cancelled", "Annullato"),
                    tr(
                        "No recurring post changed.",
                        "Nessun post ricorrente modificato.",
                    ),
                )),
            )
        }
        ["open", post] => detail(recurring, ctx, scope, post).await?,
        ["pause", post, revision] => {
            change_state(recurring, ctx, scope, post, revision, PostState::Paused).await?
        }
        ["resume", post, revision] => {
            change_state(recurring, ctx, scope, post, revision, PostState::Active).await?
        }
        ["delete", post, revision] => delete_review(recurring, ctx, scope, post, revision).await?,
        ["remove", post, revision] => remove(recurring, ctx, scope, post, revision).await?,
        ["edit", post] => edit(recurring, ctx, scope, post).await?,
        _ => session::stale(),
    };
    Ok(reply)
}

async fn home(recurring: &Recurring, ctx: &Context, scope: &Scope) -> sqlx::Result<Reply> {
    let store = super::store::Store(recurring.pool.clone());
    let posts = store.list(&scope.server).await?;
    let snapshot = recurring.settings.admins.directory.server(&scope.server);
    let mut card = Card::new()
        .title(tr("Recurring posts", "Post ricorrenti"))
        .text(tr(
            "Publish a new message automatically every 30 minutes to 7 days. The first post is sent after the selected interval.",
            "Pubblica un nuovo messaggio ogni 30 minuti - 7 giorni. Il primo invio avviene dopo l'intervallo scelto.",
        ));
    let mut choices = Vec::new();
    for post in posts.iter().take(20) {
        let channel = snapshot
            .as_ref()
            .and_then(|server| server.text_channels().get(&post.channel))
            .map(|name| format!("#{}", session::display(name)))
            .unwrap_or_else(|| post.channel.to_string());
        card = card.field(
            format!("{} · {}", post.title, post.state.label()),
            format!(
                "{} · {} · {}",
                channel,
                interval_label(post.interval_seconds),
                post.mention.label()
            ),
        );
        choices.push(
            MenuChoice::new(
                post.id.clone(),
                format!(
                    "{} · {}",
                    post.title.chars().take(32).collect::<String>(),
                    post.state.label()
                ),
            )
            .expect("recurring post choice"),
        );
    }
    if posts.is_empty() {
        card = card.field(
            tr("No posts yet", "Nessun post"),
            tr(
                "Create the first recurring post for a text or announcement channel.",
                "Crea il primo post ricorrente per un canale testuale o annunci.",
            ),
        );
    }
    let card = ui::illustrated(card, recurring.settings.tools_art.as_deref())
        .expect("validated tools picture");
    let mut reply = ui::private(card).with_button(ui::primary(
        "posts:new",
        tr("New recurring post", "Nuovo post ricorrente"),
    ));
    if !choices.is_empty() {
        reply = reply.with_menu(
            Menu::new(
                ui::component("posts:open-menu"),
                Some(tr("Open a post", "Apri un post").into()),
                choices,
            )
            .expect("recurring post list"),
        );
    }
    reply = reply.with_button(ui::button("open-setup", tr("Setup", "Configurazione")));
    Ok(recurring.page(ctx, reply))
}

async fn detail(
    recurring: &Recurring,
    ctx: &Context,
    scope: &Scope,
    id: &str,
) -> sqlx::Result<Reply> {
    let store = super::store::Store(recurring.pool.clone());
    let Some(post) = store.get(&scope.server, id).await? else {
        return Ok(session::stale());
    };
    let mut card = post_card(&post);
    if let Some(name) = recurring
        .settings
        .admins
        .directory
        .server(&scope.server)
        .and_then(|server| {
            server
                .text_channels()
                .get(&post.channel)
                .map(|n| n.to_string())
        })
    {
        card = card.field(
            tr("Channel", "Canale"),
            format!("#{}", session::display(&name)),
        );
    } else {
        card = card.field(tr("Channel", "Canale"), post.channel.to_string());
    }
    if let Some(last) = post.last_posted_at {
        card = card.field(tr("Last posted", "Ultimo invio"), session::age(last));
    }
    let mut reply = ui::private(card);
    match post.state {
        PostState::Active => {
            reply = reply.with_button(ui::button(
                &format!("posts:pause:{}:{}", post.id, post.revision),
                tr("Pause", "Sospendi"),
            ));
        }
        PostState::Paused | PostState::Blocked | PostState::Uncertain => {
            reply = reply.with_button(ui::primary(
                &format!("posts:resume:{}:{}", post.id, post.revision),
                if post.state == PostState::Uncertain {
                    tr("I checked it: resume", "Ho verificato: riprendi")
                } else {
                    tr("Resume", "Riprendi")
                },
            ));
        }
    }
    reply = reply
        .with_button(ui::button(
            &format!("posts:edit:{}", post.id),
            tr("Edit", "Modifica"),
        ))
        .with_button(ui::button(
            &format!("posts:delete:{}:{}", post.id, post.revision),
            tr("Delete", "Elimina"),
        ));
    Ok(recurring.page(ctx, super::back(reply)))
}

async fn channel_picker(
    recurring: &Recurring,
    ctx: &Context,
    scope: &Scope,
    draft: Option<Draft>,
) -> sqlx::Result<Reply> {
    let Some(server) = recurring.settings.admins.directory.server(&scope.server) else {
        return Ok(session::stale());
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
            .expect("channel choice")
        })
        .collect::<Vec<_>>();
    if choices.is_empty() {
        return Ok(super::back(ui::note(
            tr("No channel available", "Nessun canale disponibile"),
            tr(
                "I need to see at least one text or announcement channel.",
                "Devo vedere almeno un canale testuale o annunci.",
            ),
        )));
    }
    let nonce = ctx.interaction_id().as_str().to_owned();
    let draft = draft.unwrap_or_else(|| Draft::new(scope, nonce.clone()));
    if !recurring.pending.offer(scope, ctx, draft).await {
        return Ok(session::stale());
    }
    let menu = Menu::new(
        ui::component(&format!("posts:channel:{nonce}")),
        Some(tr("Post channel", "Canale del post").into()),
        choices,
    )
    .expect("channel picker");
    Ok(recurring.page(
        ctx,
        ui::scene(
            tr("Choose the channel", "Scegli il canale"),
            tr(
                "Each recurrence creates a new message here.",
                "Ogni ricorrenza creerà un nuovo messaggio qui.",
            ),
            recurring.settings.channel_art.as_deref(),
        )
        .with_menu(menu)
        .with_button(ui::button("posts", tr("Cancel", "Annulla"))),
    ))
}

async fn menu(
    recurring: &Recurring,
    ctx: &Context,
    scope: &Scope,
    args: &[&str],
) -> sqlx::Result<Reply> {
    match args {
        ["open-menu"] => {
            let Some(id) = ctx.values().first() else {
                return Ok(session::stale());
            };
            detail(recurring, ctx, scope, id).await
        }
        ["channel", nonce] => {
            let Some(mut draft) = recurring.pending.take(scope, nonce).await else {
                return Ok(session::stale());
            };
            let Some(channel) = ctx
                .values()
                .first()
                .and_then(|value| MatadorId::parse(value).ok())
            else {
                return Ok(session::stale());
            };
            draft.channel = channel;
            if !recurring.pending.offer(scope, ctx, draft).await {
                return Ok(session::stale());
            }
            Ok(content_form(ctx))
        }
        ["mention", nonce] => {
            let Some(mut draft) = recurring.pending.take(scope, nonce).await else {
                return Ok(session::stale());
            };
            let Some(choice) = ctx.values().first() else {
                return Ok(session::stale());
            };
            match choice.as_str() {
                "none" => draft.mention = Mention::None,
                "here" => draft.mention = Mention::Here,
                "everyone" => draft.mention = Mention::Everyone,
                "role" => {
                    if !recurring.pending.offer(scope, ctx, draft).await {
                        return Ok(session::stale());
                    }
                    return Ok(role_picker(recurring, ctx, scope));
                }
                _ => return Ok(session::stale()),
            }
            if !recurring.pending.offer(scope, ctx, draft.clone()).await {
                return Ok(session::stale());
            }
            Ok(preview(recurring, ctx, scope, &draft))
        }
        ["role", nonce] => {
            let Some(mut draft) = recurring.pending.take(scope, nonce).await else {
                return Ok(session::stale());
            };
            let Some(role) = ctx
                .values()
                .first()
                .and_then(|value| MatadorId::parse(value).ok())
            else {
                return Ok(session::stale());
            };
            let exists = recurring
                .settings
                .admins
                .directory
                .server(&scope.server)
                .is_some_and(|server| server.role_name(&role).is_some());
            if !exists {
                return Ok(session::stale());
            }
            draft.mention = Mention::Role(role);
            if !recurring.pending.offer(scope, ctx, draft.clone()).await {
                return Ok(session::stale());
            }
            Ok(preview(recurring, ctx, scope, &draft))
        }
        _ => Ok(session::stale()),
    }
}

fn content_form(ctx: &Context) -> Reply {
    let nonce = ctx.interaction_id();
    let fields = vec![
        FormField::new(
            ui::component("title"),
            tr("Title (1-80 characters)", "Titolo (1-80 caratteri)"),
            false,
        )
        .expect("title field"),
        FormField::new(
            ui::component("body"),
            tr(
                "Message (1-1000 characters, no @ in the text)",
                "Testo (1-1000 caratteri, senza @ nel testo)",
            ),
            true,
        )
        .expect("body field"),
        FormField::new(
            ui::component("minutes"),
            tr(
                "Interval in minutes (30-10080)",
                "Intervallo in minuti (30-10080)",
            ),
            false,
        )
        .expect("interval field"),
    ];
    let form = Form::new(
        ui::component(&format!("posts:form:{nonce}")),
        tr("Recurring post", "Post ricorrente"),
        fields,
    )
    .expect("recurring post form");
    Reply::default().with_form(form)
}

async fn form(
    recurring: &Recurring,
    ctx: &Context,
    scope: &Scope,
    args: &[&str],
) -> sqlx::Result<Reply> {
    match args {
        ["form", nonce] => content_submit(recurring, ctx, scope, nonce).await,
        ["color", nonce] => color_submit(recurring, ctx, scope, nonce).await,
        ["picture", nonce] => picture_submit(recurring, ctx, scope, nonce).await,
        _ => Ok(session::stale()),
    }
}

async fn content_submit(
    recurring: &Recurring,
    ctx: &Context,
    scope: &Scope,
    nonce: &str,
) -> sqlx::Result<Reply> {
    let Some(mut draft) = recurring.pending.take(scope, nonce).await else {
        return Ok(session::stale());
    };
    let title = ctx.text_option("title").unwrap_or_default().trim();
    let body = ctx
        .text_option("body")
        .unwrap_or_default()
        .trim()
        .replace("\r\n", "\n");
    let minutes = ctx
        .text_option("minutes")
        .unwrap_or_default()
        .trim()
        .parse::<i64>()
        .ok()
        .filter(|minutes| valid_interval(*minutes));
    let Some(minutes) = minutes else {
        return Ok(super::back(ui::note(
            tr("Check the interval", "Controlla l'intervallo"),
            tr(
                "Use a whole number from 30 to 10080 minutes.",
                "Usa un numero intero da 30 a 10080 minuti.",
            ),
        )));
    };
    if !valid_text(title, &body) {
        return Ok(super::back(ui::note(
            tr("Check the text", "Controlla il testo"),
            tr(
                "Use a title of 1-80 characters and a message of 1-1000 characters. Mentions are configured separately.",
                "Usa un titolo di 1-80 caratteri e un testo di 1-1000 caratteri. Le menzioni si configurano separatamente.",
            ),
        )));
    }
    draft.title = title.into();
    draft.body = body;
    draft.interval_minutes = minutes;
    if !recurring.pending.offer(scope, ctx, draft).await {
        return Ok(session::stale());
    }
    let nonce = ctx.interaction_id();
    let choices = vec![
        MenuChoice::new("none", tr("No mention", "Nessuna menzione")).expect("mention choice"),
        MenuChoice::new("role", tr("One role", "Un ruolo")).expect("mention choice"),
        MenuChoice::new("here", "@here").expect("mention choice"),
        MenuChoice::new("everyone", "@everyone").expect("mention choice"),
    ];
    let menu = Menu::new(
        ui::component(&format!("posts:mention:{nonce}")),
        Some(tr("Mention", "Menzione").into()),
        choices,
    )
    .expect("mention picker");
    Ok(recurring.page(
        ctx,
        ui::note(
            tr("Choose a mention", "Scegli una menzione"),
            tr(
                "Mentions are inserted outside the card text. @here and @everyone can notify many people.",
                "Le menzioni sono inserite fuori dal testo della scheda. @here ed @everyone possono notificare molte persone.",
            ),
        )
        .with_menu(menu)
        .with_button(ui::button(
            &format!("posts:cancel:{nonce}"),
            tr("Cancel", "Annulla"),
        )),
    ))
}

async fn preview_page(
    recurring: &Recurring,
    ctx: &Context,
    scope: &Scope,
    nonce: &str,
) -> sqlx::Result<Reply> {
    let Some(draft) = recurring.pending.take(scope, nonce).await else {
        return Ok(session::stale());
    };
    if !recurring.pending.offer(scope, ctx, draft.clone()).await {
        return Ok(session::stale());
    }
    Ok(preview(recurring, ctx, scope, &draft))
}

async fn color_form(
    recurring: &Recurring,
    ctx: &Context,
    scope: &Scope,
    nonce: &str,
) -> sqlx::Result<Reply> {
    let Some(draft) = recurring.pending.take(scope, nonce).await else {
        return Ok(session::stale());
    };
    if !recurring.pending.offer(scope, ctx, draft).await {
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
    .expect("recurring color field");
    let form = Form::new(
        ui::component(&format!("posts:color:{}", ctx.interaction_id())),
        tr("Card color", "Colore della scheda"),
        vec![field],
    )
    .expect("recurring color form");
    Ok(Reply::default().with_form(form))
}

async fn picture_form(
    recurring: &Recurring,
    ctx: &Context,
    scope: &Scope,
    nonce: &str,
) -> sqlx::Result<Reply> {
    let Some(draft) = recurring.pending.take(scope, nonce).await else {
        return Ok(session::stale());
    };
    if !recurring.pending.offer(scope, ctx, draft).await {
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
    .expect("recurring picture field");
    let form = Form::new(
        ui::component(&format!("posts:picture:{}", ctx.interaction_id())),
        tr("Recurring post image", "Immagine del post ricorrente"),
        vec![field],
    )
    .expect("recurring picture form");
    Ok(Reply::default().with_form(form))
}

async fn customization_error(
    recurring: &Recurring,
    ctx: &Context,
    scope: &Scope,
    draft: Draft,
    title: &'static str,
    text: &'static str,
) -> sqlx::Result<Reply> {
    if !recurring.pending.offer(scope, ctx, draft).await {
        return Ok(session::stale());
    }
    let nonce = ctx.interaction_id();
    Ok(recurring.page(
        ctx,
        ui::note(title, text).with_button(ui::button(
            &format!("posts:preview:{nonce}"),
            tr("Back to preview", "Torna all'anteprima"),
        )),
    ))
}

async fn color_submit(
    recurring: &Recurring,
    ctx: &Context,
    scope: &Scope,
    nonce: &str,
) -> sqlx::Result<Reply> {
    let Some(mut draft) = recurring.pending.take(scope, nonce).await else {
        return Ok(session::stale());
    };
    let value = ctx.text_option("value").unwrap_or_default().trim();
    let color = if ui::is_none_keyword(value) {
        None
    } else if CardColor::parse(value).is_ok() {
        Some(value.to_ascii_lowercase())
    } else {
        return customization_error(
            recurring,
            ctx,
            scope,
            draft,
            tr("Check the color", "Controlla il colore"),
            tr(
                "Use a hex color such as #8a7cff or none.",
                "Usa un colore esadecimale come #8a7cff oppure none.",
            ),
        )
        .await;
    };
    draft.color = color;
    if !recurring.pending.offer(scope, ctx, draft.clone()).await {
        return Ok(session::stale());
    }
    Ok(preview(recurring, ctx, scope, &draft))
}

async fn picture_submit(
    recurring: &Recurring,
    ctx: &Context,
    scope: &Scope,
    nonce: &str,
) -> sqlx::Result<Reply> {
    let Some(mut draft) = recurring.pending.take(scope, nonce).await else {
        return Ok(session::stale());
    };
    let value = ctx.text_option("picture").unwrap_or_default().trim();
    let picture = if ui::is_none_keyword(value) {
        None
    } else {
        match artwork::media_key(value) {
            Some(key) => Some(key),
            None => {
                return customization_error(
                    recurring,
                    ctx,
                    scope,
                    draft,
                    tr("Check the image", "Controlla l'immagine"),
                    ui::invalid_image(),
                )
                .await;
            }
        }
    };
    draft.picture = picture;
    if !recurring.pending.offer(scope, ctx, draft.clone()).await {
        return Ok(session::stale());
    }
    Ok(preview(recurring, ctx, scope, &draft))
}

fn role_picker(recurring: &Recurring, ctx: &Context, scope: &Scope) -> Reply {
    let Some(server) = recurring.settings.admins.directory.server(&scope.server) else {
        return session::stale();
    };
    let mut roles = server
        .roles()
        .into_iter()
        .flat_map(|roles| roles.keys())
        .filter(|role| role.as_str() != scope.server.as_str())
        .filter_map(|role| Some((role.clone(), server.role_name(role)?.to_owned())))
        .collect::<Vec<_>>();
    roles.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.as_str().cmp(b.0.as_str())));
    let choices = roles
        .into_iter()
        .take(25)
        .map(|(role, name)| {
            MenuChoice::new(
                role.as_str(),
                session::display(&name).chars().take(45).collect::<String>(),
            )
            .expect("role choice")
        })
        .collect::<Vec<_>>();
    if choices.is_empty() {
        return super::back(ui::note(
            tr("No roles available", "Nessun ruolo disponibile"),
            tr(
                "Create the role in Matador first.",
                "Crea prima il ruolo su Matador.",
            ),
        ));
    }
    let nonce = ctx.interaction_id();
    let menu = Menu::new(
        ui::component(&format!("posts:role:{nonce}")),
        Some(tr("Mention role", "Ruolo da menzionare").into()),
        choices,
    )
    .expect("role picker");
    recurring.page(
        ctx,
        ui::scene(
            tr("Choose the role", "Scegli il ruolo"),
            tr(
                "The role mention is added as message content before the card.",
                "La menzione del ruolo sarà aggiunta come contenuto prima della scheda.",
            ),
            recurring.settings.roles_art.as_deref(),
        )
        .with_menu(menu)
        .with_button(ui::button(
            &format!("posts:cancel:{nonce}"),
            tr("Cancel", "Annulla"),
        )),
    )
}

fn preview(recurring: &Recurring, ctx: &Context, scope: &Scope, draft: &Draft) -> Reply {
    let now = session::now();
    let post = draft.post(scope, now);
    let mut card = post_card(&post);
    if draft.mention.mass() {
        card = card.footer(tr(
            "Warning: this recurring post can notify many people every time it is published.",
            "Attenzione: questo post ricorrente può notificare molte persone a ogni pubblicazione.",
        ));
    }
    let mut preview = Card::new().title(&draft.title).text(&draft.body);
    if let Some(color) = &draft.color {
        preview = preview.color(color).expect("validated recurring color");
    }
    if let Some(picture) = &draft.picture {
        preview = preview
            .picture(picture)
            .expect("validated recurring picture");
    }
    let nonce = ctx.interaction_id();
    recurring.page(
        ctx,
        ui::private(card)
            .with_card(preview)
            .with_button(ui::button(
                &format!("posts:color-form:{nonce}"),
                tr("Card color", "Colore della scheda"),
            ))
            .with_button(ui::button(
                &format!("posts:picture-form:{nonce}"),
                tr("Image", "Immagine"),
            ))
            .with_button(ui::primary(
                &format!("posts:confirm:{nonce}"),
                if draft.editing_revision.is_some() {
                    tr("Save recurring post", "Salva post ricorrente")
                } else {
                    tr("Create recurring post", "Crea post ricorrente")
                },
            ))
            .with_button(ui::button(
                &format!("posts:cancel:{nonce}"),
                tr("Cancel", "Annulla"),
            )),
    )
}

async fn confirm(
    recurring: &Recurring,
    ctx: &Context,
    scope: &Scope,
    nonce: &str,
) -> sqlx::Result<Reply> {
    let Some(draft) = recurring.pending.take(scope, nonce).await else {
        return Ok(session::stale());
    };
    let now = session::now();
    let post = draft.post(scope, now);
    let store = super::store::Store(recurring.pool.clone());
    if draft.editing_revision.is_none() {
        let (server_count, channel_count) =
            store.active_counts(&scope.server, &post.channel).await?;
        if server_count >= MAX_ACTIVE_PER_SERVER || channel_count >= MAX_ACTIVE_PER_CHANNEL {
            return Ok(super::back(ui::note(
                tr("Recurring post limit", "Limite post ricorrenti"),
                tr(
                    "Use up to 25 active posts per server and 10 per channel.",
                    "Puoi usare fino a 25 post attivi per server e 10 per canale.",
                ),
            )));
        }
    }
    let saved = if draft.editing_revision.is_some() {
        store.replace(&post, now).await?
    } else {
        store.create(&post, now).await?
    };
    if !saved {
        return Ok(session::stale());
    }
    Ok(recurring.page(
        ctx,
        super::back(ui::note(
            tr("Recurring post saved", "Post ricorrente salvato"),
            tr(
                "The first message will be published after the selected interval.",
                "Il primo messaggio sarà pubblicato dopo l'intervallo selezionato.",
            ),
        )),
    ))
}

async fn change_state(
    recurring: &Recurring,
    ctx: &Context,
    scope: &Scope,
    id: &str,
    revision: &str,
    state: PostState,
) -> sqlx::Result<Reply> {
    let Ok(revision) = revision.parse::<i64>() else {
        return Ok(session::stale());
    };
    let store = super::store::Store(recurring.pool.clone());
    let Some(post) = store.get(&scope.server, id).await? else {
        return Ok(session::stale());
    };
    let now = session::now();
    let next = (state == PostState::Active).then_some(now + post.interval_seconds);
    if !store
        .set_state(&scope.server, id, revision, state, next, now)
        .await?
    {
        return Ok(session::stale());
    }
    detail(recurring, ctx, scope, id).await
}

async fn delete_review(
    recurring: &Recurring,
    ctx: &Context,
    scope: &Scope,
    id: &str,
    revision: &str,
) -> sqlx::Result<Reply> {
    let store = super::store::Store(recurring.pool.clone());
    let Some(post) = store.get(&scope.server, id).await? else {
        return Ok(session::stale());
    };
    Ok(recurring.page(
        ctx,
        ui::note(
            tr("Delete recurring post?", "Eliminare il post ricorrente?"),
            tr(
                "Future automatic messages stop. Messages already published stay in the channel.",
                "I prossimi messaggi automatici si fermano. Quelli già pubblicati restano nel canale.",
            ),
        )
        .with_button(ui::primary(
            &format!("posts:remove:{}:{revision}", post.id),
            tr("Delete post", "Elimina post"),
        ))
        .with_button(ui::button(
            &format!("posts:open:{}", post.id),
            tr("Keep it", "Mantieni"),
        )),
    ))
}

async fn remove(
    recurring: &Recurring,
    ctx: &Context,
    scope: &Scope,
    id: &str,
    revision: &str,
) -> sqlx::Result<Reply> {
    let Ok(revision) = revision.parse::<i64>() else {
        return Ok(session::stale());
    };
    let store = super::store::Store(recurring.pool.clone());
    if !store.delete(&scope.server, id, revision).await? {
        return Ok(session::stale());
    }
    home(recurring, ctx, scope).await
}

async fn edit(
    recurring: &Recurring,
    ctx: &Context,
    scope: &Scope,
    id: &str,
) -> sqlx::Result<Reply> {
    let store = super::store::Store(recurring.pool.clone());
    let Some(post) = store.get(&scope.server, id).await? else {
        return Ok(session::stale());
    };
    channel_picker(recurring, ctx, scope, Some(Draft::from(&post))).await
}
