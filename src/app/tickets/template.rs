use serde::{Deserialize, Serialize};
use sqlx::Result;
use torero::components::{Card, Menu, MenuChoice};
use torero::{Context, Reply};

use super::{Desk, Scope, Tickets, session};
use crate::app::icon::{Icon, Icons};
use crate::app::language::tr;
use crate::app::ui;

pub(super) const MAX_TOPICS: usize = 6;

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub(super) struct Topic {
    pub label: String,
    pub hint: String,
    pub question: String,
    pub active: bool,
}

impl Topic {
    fn new(label: &str, hint: &str, question: &str) -> Self {
        Self {
            label: label.into(),
            hint: hint.into(),
            question: question.into(),
            active: true,
        }
    }

    pub fn input(ctx: &Context) -> Option<Self> {
        let label = single(ctx, "label", 24)?;
        let hint = single(ctx, "hint", 100)?;
        let question = single(ctx, "question", 44)?;
        Some(Self::new(label, hint, question))
    }
}

pub(super) fn single<'a>(ctx: &'a Context, key: &str, limit: usize) -> Option<&'a str> {
    session::input(ctx, key, limit).filter(|s| !s.contains(['\n', '@', '<', '>']))
}

#[derive(Serialize, Deserialize, Default)]
pub(super) struct Template {
    #[serde(default)]
    pub compact: bool,
    #[serde(default)]
    pub panel_version: i64,
    pub title: Option<String>,
    pub text: Option<String>,
    pub picture: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub footer: Option<String>,
    pub slots: [Option<Topic>; MAX_TOPICS],
    pub agents: Vec<String>,
    #[serde(skip)]
    pub revision: i64,
    #[serde(default)]
    pub rooms: Option<super::rooms::RoomConfig>,
}

impl Template {
    pub fn topics(&self) -> Vec<Topic> {
        let defaults = [
            Topic::new(
                tr("Support", "Assistenza"),
                tr(
                    "Access, channels or server settings.",
                    "Accesso, canali o impostazioni del server.",
                ),
                tr("What are you trying to do?", "Dove ti sei bloccato?"),
            ),
            Topic::new(
                tr("Report", "Segnalazione"),
                tr(
                    "Tell staff about an incident in private.",
                    "Racconta allo staff cosa è successo.",
                ),
                tr(
                    "What happened, where and when?",
                    "Cos'è successo, dove e quando?",
                ),
            ),
            Topic::new(
                tr("Appeal", "Ricorso"),
                tr(
                    "Ask staff to review a decision.",
                    "Chiedi allo staff di rivedere una decisione.",
                ),
                tr(
                    "Which decision should we review and why?",
                    "Quale decisione vuoi contestare e perché?",
                ),
            ),
        ];
        self.slots
            .iter()
            .enumerate()
            .map_while(|(i, t)| t.as_ref().or_else(|| defaults.get(i)).cloned())
            .collect()
    }

    pub fn topic(&self, index: usize) -> Option<Topic> {
        self.topics().get(index).filter(|t| t.active).cloned()
    }

    pub fn agent(&self, scope: &Scope) -> bool {
        self.agents.iter().any(|v| v == scope.person.as_str())
    }
}

impl Tickets {
    pub async fn template(&self, scope: &Scope) -> Result<Template> {
        let row = sqlx::query_as::<_, (i64, String)>(
            "SELECT revision,template FROM support_desks WHERE server_id=$1",
        )
        .bind(scope.server.as_str())
        .fetch_optional(&self.0)
        .await?;
        let Some((revision, json)) = row else {
            return Ok(Template::default());
        };
        let mut template: Template = serde_json::from_str(&json)
            .map_err(|_| sqlx::Error::Protocol("invalid support desk".into()))?;
        template.revision = revision;
        Ok(template)
    }

    pub async fn save_template(&self, scope: &Scope, template: &mut Template) -> Result<bool> {
        template.panel_version += 1;
        self.persist(scope, template, None).await
    }

    pub(super) async fn persist(
        &self,
        scope: &Scope,
        template: &Template,
        removed: Option<&str>,
    ) -> Result<bool> {
        let body = serde_json::to_string(template)
            .map_err(|_| sqlx::Error::Protocol("invalid support desk".into()))?;
        let mut tx = self.0.begin().await?;
        // The previous room config decides whether existing automatic-removal
        // schedules survive: any difference resets the owner approval, so
        // every pending schedule for the server is cancelled in the same
        // transaction and never re-armed, even if the policy returns later.
        let previous = sqlx::query_scalar::<_, String>(
            "SELECT template FROM support_desks WHERE server_id=$1",
        )
        .bind(scope.server.as_str())
        .fetch_optional(&mut *tx)
        .await?;
        let previous_rooms = previous
            .as_deref()
            .and_then(|json| serde_json::from_str::<Template>(json).ok())
            .and_then(|old| old.rooms);
        let result = if template.revision == 0 {
            sqlx::query("INSERT INTO support_desks(server_id,template,revision) VALUES ($1,$2,1) ON CONFLICT DO NOTHING")
                .bind(scope.server.as_str()).bind(body).execute(&mut *tx).await?
        } else {
            sqlx::query("UPDATE support_desks SET template=$1,revision=revision+1 WHERE server_id=$2 AND revision=$3")
                .bind(body).bind(scope.server.as_str()).bind(template.revision).execute(&mut *tx).await?
        };
        if result.rows_affected() != 1 {
            return Ok(false);
        }
        if let Some(person) = removed {
            let now = session::now();
            loop {
                let released=sqlx::query_as::<_,(String,i64)>(
                    "UPDATE tickets SET assigned=NULL,waiting_staff=1,updated_at=$1,revision=revision+1
                    WHERE server_id=$2 AND assigned=$3 AND closed=0 AND ticket_id IN
                    (SELECT ticket_id FROM tickets WHERE server_id=$2 AND assigned=$3 AND closed=0 LIMIT 64)
                    RETURNING ticket_id,revision"
                ).bind(now).bind(scope.server.as_str()).bind(person).fetch_all(&mut *tx).await?;
                if released.is_empty() {
                    break;
                }
                for (id, rev) in released {
                    super::store::append(&mut tx, scope, &id, rev, super::Action::Release, now)
                        .await?;
                }
            }
        }
        if previous_rooms != template.rooms {
            super::rooms::Rooms(self.0.clone())
                .cancel_schedules(scope.server.as_str(), &mut tx)
                .await?;
        }
        tx.commit().await?;
        Ok(true)
    }
}

impl Desk {
    pub fn panel(&self, scope: &Scope, template: &Template) -> Reply {
        let icons = Icons::lookup(Some(&self.settings.admins.directory), Some(&scope.server));
        let title = template
            .title
            .as_deref()
            .unwrap_or(tr("How can we help?", "Come possiamo aiutarti?"));
        let intro = template.text.as_deref().unwrap_or(tr(
            "Choose a topic. Your message goes to staff, not this channel.",
            "Scegli un argomento. Il tuo messaggio arriverà allo staff, non al canale.",
        ));
        let mut header = Card::new().title(title).text(icons.text(Icon::Home, intro));
        let picture = match template.picture.as_deref() {
            Some("none") => None,
            Some(p) => Some(p),
            None => self
                .settings
                .ticket_art
                .as_deref()
                .or(self.settings.home.as_deref()),
        };
        if let Some(pic) = picture
            && let Ok(card) = header.clone().picture(pic)
        {
            header = card;
        }
        if let Some(color) = template.color.as_deref()
            && let Ok(card) = header.clone().color(color)
        {
            header = card;
        }
        if let Some(footer) = template.footer.as_deref() {
            header = header.footer(footer);
        }
        let mut menu = Card::new().title(tr("Open a ticket", "Apri un ticket"));
        if let Some(color) = template.color.as_deref()
            && let Ok(card) = menu.clone().color(color)
        {
            menu = card;
        }
        let mut choices = Vec::new();
        let action = format!("desk:open:{}:{}", scope.server, template.panel_version);
        let mut reply = Reply::default().without_previews().with_card(header);
        for (i, t) in template
            .topics()
            .iter()
            .enumerate()
            .filter(|(_, t)| t.active)
        {
            let icon = [Icon::Info, Icon::Notice, Icon::Edit][i % 3];
            menu = menu.field(&t.label, icons.text(icon, &t.hint));
            if template.compact {
                choices.push(MenuChoice::new(i.to_string(), &t.label).expect("validated topic"));
            } else {
                reply = reply.with_button(ui::button(&format!("{action}:{i}"), &t.label));
            }
        }
        if !choices.is_empty() {
            let hint = tr("Choose a category", "Scegli una categoria");
            reply = reply.with_menu(
                Menu::new(ui::component(&action), Some(hint.into()), choices)
                    .expect("one to six topics"),
            );
        }
        reply
            .with_card(menu.footer(tr(
                "Never share passwords or access codes.",
                "Non inviare password o codici di accesso.",
            )))
            .with_button(ui::button("desk", tr("My tickets", "I miei ticket")))
    }
}

#[cfg(test)]
mod tests {
    use super::Template;

    #[test]
    fn legacy_template_json_deserializes_with_default_color_and_footer() {
        let json = r#"{"compact":true,"panel_version":2,"title":"Help","text":null,"picture":null,"slots":[null,null,null,null,null,null],"agents":[]}"#;
        let parsed: Template = serde_json::from_str(json).expect("legacy template parses");
        assert!(parsed.compact);
        assert_eq!(parsed.panel_version, 2);
        assert_eq!(parsed.title.as_deref(), Some("Help"));
        assert!(parsed.color.is_none());
        assert!(parsed.footer.is_none());
    }

    #[test]
    fn template_round_trips_custom_color_and_footer() {
        let t = Template {
            color: Some("#8a7cff".into()),
            footer: Some("Staff replies within 24h.".into()),
            ..Default::default()
        };
        let json = serde_json::to_string(&t).expect("serialize");
        let back: Template = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back.color.as_deref(), Some("#8a7cff"));
        assert_eq!(back.footer.as_deref(), Some("Staff replies within 24h."));
    }
}
