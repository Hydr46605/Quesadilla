use sqlx::Result;
use torero::commands::CommandOption;
use torero::components::{Card, Form, FormField, Menu, MenuChoice};
use torero::{Command, Context, Reply};

use super::{Desk, Prompt, Scope, session};
use crate::app::language::tr;
use crate::app::ui;

pub(in crate::app) fn faq_command() -> Command {
    Command::chat("faq", "Search this server's frequently asked questions")
        .with_option(CommandOption::text("search").about("Words in the question or answer"))
}

#[derive(sqlx::FromRow)]
pub(super) struct Article {
    pub id: String,
    pub revision: i64,
    title: String,
    pub answer: String,
    published: i64,
}

pub(super) enum Edit {
    Draft(String, i64),
    Publish(Article),
}

impl Article {
    pub fn title(&self) -> &str {
        &self.title
    }
    pub fn body(&self) -> &str {
        &self.answer
    }
    pub fn published(&self) -> bool {
        self.published == 1
    }

    fn card(&self) -> Card {
        Card::new()
            .title(session::display(&self.title))
            .text(session::display(&self.answer))
    }
}

impl Desk {
    pub(super) async fn all_articles(&self, scope: &Scope) -> Result<Vec<Article>> {
        sqlx::query_as("SELECT article AS id,revision,title,answer,published FROM server_faq WHERE server_id=$1 ORDER BY title LIMIT 20")
            .bind(scope.server.as_str()).fetch_all(&self.tickets.0).await
    }
    pub(super) async fn find_article(&self, scope: &Scope, id: &str) -> Result<Option<Article>> {
        sqlx::query_as("SELECT article AS id,revision,title,answer,published FROM server_faq WHERE server_id=$1 AND article=$2 AND published=1")
            .bind(scope.server.as_str()).bind(id).fetch_optional(&self.tickets.0).await
    }

    pub(super) async fn articles(
        &self,
        scope: &Scope,
        search: Option<&str>,
        target: Option<(&str, &str)>,
    ) -> Result<Reply> {
        let mut menu_id = "desk:faq".to_owned();
        if let Some((id, rev)) = target {
            let Some(ticket) = self.tickets.find(scope, id, true).await? else {
                return Ok(session::denied());
            };
            if ticket.requester(scope)
                || ticket.closed
                || ticket.assigned.as_deref() != Some(scope.person.as_str())
                || rev.parse().ok() != Some(ticket.revision)
            {
                return Ok(session::denied());
            }
            menu_id = format!("desk:answers:{id}:{rev}");
        }
        let rows = self.all_articles(scope).await?;
        let needle = search.unwrap_or_default().trim().to_lowercase();
        let choices = rows
            .iter()
            .filter(|row| {
                row.published == 1
                    && (row.title.to_lowercase().contains(&needle)
                        || row.answer.to_lowercase().contains(&needle))
            })
            .map(|row| {
                MenuChoice::new(&row.id, session::display(&row.title)).expect("FAQ question")
            })
            .collect::<Vec<_>>();
        let title = if target.is_some() {
            tr("Saved answers", "Risposte salvate")
        } else {
            tr("Server FAQ", "Domande frequenti")
        };
        let picture = self
            .settings
            .faq_art
            .as_deref()
            .filter(|_| target.is_none() && needle.is_empty());
        let mut reply = if choices.is_empty() {
            ui::scene(
                title,
                if needle.is_empty() {
                    tr(
                        "No published answers yet.",
                        "Non ci sono ancora risposte pubblicate.",
                    )
                } else {
                    tr(
                        "No matches. Try fewer words.",
                        "Nessun risultato. Prova con meno parole.",
                    )
                },
                picture,
            )
        } else {
            let hint = tr("Choose a question", "Scegli una domanda");
            let menu = Menu::new(ui::component(&menu_id), Some(hint.into()), choices)
                .expect("up to 20 answers");
            ui::scene(
                title,
                if target.is_some() {
                    tr(
                        "Review the reply before sending it to the requester.",
                        "Controlla la risposta prima di inviarla a chi ha aperto il ticket.",
                    )
                } else {
                    tr(
                        "Read an answer here or use /faq search to look up a word.",
                        "Scegli una domanda o cerca una parola con /faq search.",
                    )
                },
                picture,
            )
            .with_menu(menu)
        };
        if let Some((id, _)) = target {
            return Ok(reply.with_button(ui::button(
                &format!("desk:view:{id}:0"),
                tr("Back to ticket", "Torna al ticket"),
            )));
        }
        if scope.admin && rows.iter().filter(|a| a.published == 1).count() < 20 {
            reply = reply.with_button(ui::primary(
                "desk:faq:new",
                tr("Add a question", "Aggiungi domanda"),
            ));
        }
        Ok(reply.with_button(ui::button("desk", tr("My tickets", "I miei ticket"))))
    }

    pub(super) async fn article(&self, scope: &Scope, id: &str) -> Result<Reply> {
        let Some(row) = self.find_article(scope, id).await? else {
            return Ok(session::stale());
        };
        let mut reply = ui::private(row.card())
            .with_button(ui::button("desk:faq", "FAQ"))
            .with_button(ui::button(
                "desk:topics",
                tr("Still need help?", "Serve ancora aiuto?"),
            ));
        if scope.admin {
            for (op, label) in [
                ("edit", tr("Edit", "Modifica")),
                ("hide", tr("Unpublish", "Ritira")),
            ] {
                reply = reply.with_button(ui::button(
                    &format!("desk:faq:{op}:{id}:{}", row.revision),
                    label,
                ));
            }
        }
        Ok(reply)
    }

    pub(super) async fn manage_article(
        &self,
        ctx: &Context,
        scope: &Scope,
        args: &[&str],
    ) -> Result<Reply> {
        let (id, rev) = match args {
            ["new"] => {
                let rows = self.all_articles(scope).await?;
                let Some(slot) = (1..=20)
                    .map(|v| v.to_string())
                    .find(|id| !rows.iter().any(|r| r.id == *id && r.published == 1))
                else {
                    return Ok(session::stale());
                };
                let rev = rows.iter().find(|r| r.id == slot).map_or(0, |r| r.revision);
                (slot, rev)
            }
            [op @ ("edit" | "hide"), id, rev] => {
                let Some(mut row) = self.find_article(scope, id).await? else {
                    return Ok(session::stale());
                };
                if rev.parse().ok() != Some(row.revision) {
                    return Ok(session::stale());
                }
                if *op == "hide" {
                    row.published = 0;
                    return Ok(self.review_article(ctx, scope, row).await);
                }
                (row.id, row.revision)
            }
            _ => return Ok(session::stale()),
        };
        if !self
            .pending
            .offer(scope, ctx, Prompt::Article(Edit::Draft(id, rev)))
            .await
        {
            return Ok(session::stale());
        }
        let question = FormField::new(
            ui::component("title"),
            tr("Question (1–64)", "Domanda (1–64)"),
            false,
        )
        .expect("question");
        let answer = FormField::new(
            ui::component("answer"),
            tr("Answer (1–800)", "Risposta (1–800)"),
            true,
        )
        .expect("answer");
        let form = Form::new(
            ui::component(&format!("desk:submit:{}", ctx.interaction_id())),
            "FAQ",
            vec![question, answer],
        )
        .expect("article fields");
        Ok(Reply::default().with_form(form))
    }

    async fn review_article(&self, ctx: &Context, scope: &Scope, article: Article) -> Reply {
        let (label, effect) = if article.published == 1 {
            (
                tr("Publish", "Pubblica"),
                tr(
                    "Everyone on this server can read it in /faq.",
                    "Tutti i membri del server potranno leggerla con /faq.",
                ),
            )
        } else {
            (
                tr("Unpublish", "Ritira"),
                tr(
                    "Remove from /faq. Past ticket replies stay unchanged.",
                    "Non comparirà più in /faq. Le risposte già inviate non cambiano.",
                ),
            )
        };
        let card = article.card().footer(effect);
        if !self
            .pending
            .offer(scope, ctx, Prompt::Article(Edit::Publish(article)))
            .await
        {
            return session::stale();
        }
        confirmation(ctx, card, label)
    }

    pub(super) async fn submit_article(
        &self,
        ctx: &Context,
        scope: &Scope,
        edit: Edit,
        form: bool,
    ) -> Result<Reply> {
        match edit {
            Edit::Draft(id, revision) if form => {
                let (Some(title), Some(answer)) = (
                    super::template::single(ctx, "title", 64),
                    session::input(ctx, "answer", 800),
                ) else {
                    return Ok(session::stale());
                };
                Ok(self
                    .review_article(
                        ctx,
                        scope,
                        Article {
                            id,
                            revision,
                            title: title.into(),
                            answer: answer.into(),
                            published: 1,
                        },
                    )
                    .await)
            }
            Edit::Publish(row) if !form => {
                let result=sqlx::query("INSERT INTO server_faq(server_id,article,title,answer,revision,published)
                    VALUES ($1,$2,$3,$4,1,$5) ON CONFLICT(server_id,article) DO UPDATE SET title=excluded.title,
                    answer=excluded.answer,published=excluded.published,revision=server_faq.revision+1 WHERE server_faq.revision=$6")
                    .bind(scope.server.as_str()).bind(&row.id).bind(row.title).bind(row.answer).bind(row.published).bind(row.revision)
                    .execute(&self.tickets.0).await?;
                if result.rows_affected() != 1 {
                    return Ok(session::stale());
                }
                self.articles(scope, None, None).await
            }
            _ => Ok(session::stale()),
        }
    }

    pub(super) async fn answer(
        &self,
        ctx: &Context,
        scope: &Scope,
        id: &str,
        rev: &str,
        key: &str,
    ) -> Result<Reply> {
        let Some(ticket) = self.tickets.find(scope, id, true).await? else {
            return Ok(session::denied());
        };
        let Some(row) = self.find_article(scope, key).await? else {
            return Ok(session::stale());
        };
        if rev.parse().ok() != Some(ticket.revision)
            || !ticket.allows(scope, true, super::Action::Answer(&row))
        {
            return Ok(session::denied());
        }
        let card = row.card().footer(format!(
            "{} · {}",
            ticket.reference(),
            session::display(&ticket.subject)
        ));
        if !self
            .pending
            .offer(scope, ctx, Prompt::Answer(ticket.id, ticket.revision, row))
            .await
        {
            return Ok(session::stale());
        }
        Ok(confirmation(ctx, card, tr("Send answer", "Invia risposta")))
    }
}

fn confirmation(ctx: &Context, card: Card, label: &str) -> Reply {
    let id = ctx.interaction_id();
    ui::private(card)
        .with_button(ui::primary(&format!("desk:confirm:{id}"), label))
        .with_button(ui::button(
            &format!("desk:cancel:{id}"),
            tr("Cancel", "Annulla"),
        ))
}
