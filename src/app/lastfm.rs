use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use sqlx::AnyPool;
use tokio::sync::Mutex;
use tokio::time::{Instant, timeout};
use torero::commands::CommandOption;
use torero::components::Card;
use torero::{Command, Context, Reply, Router};

use super::language::tr;
use super::session::{self, Pending, Scope};
use super::ui;
use crate::config::ServerSettings;

const ENDPOINT: &str = "https://ws.audioscrobbler.com/2.0/";
const LIMIT: usize = 96 * 1024;

pub(super) fn command() -> Command {
    Command::chat(
        "lastfm",
        "Check your current track and recent Last.fm listens privately",
    )
    .with_option(
        CommandOption::text("user")
            .about("Public Last.fm username, or omit for your saved profile"),
    )
}

pub(super) fn register(
    router: &mut Router,
    settings: Arc<ServerSettings>,
    pool: AnyPool,
) -> torero::Result<()> {
    install(router, settings, pool, ENDPOINT.to_owned())
}

pub(super) fn install(
    router: &mut Router,
    settings: Arc<ServerSettings>,
    pool: AnyPool,
    endpoint: String,
) -> torero::Result<()> {
    let languages = settings.languages.clone();
    let music = Arc::new(Music {
        settings,
        pool,
        pending: Pending::new(),
        client: reqwest::Client::builder()
            .user_agent(concat!("Quesadilla/", env!("CARGO_PKG_VERSION")))
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(2))
            .build()
            .ok(),
        endpoint,
        next: Mutex::new(Instant::now()),
    });
    let handler = languages.wrap(move |ctx: Context| {
        let music = music.clone();
        async move {
            let Some(scope) = Scope::current(&ctx, &music.settings) else {
                return Ok(session::denied());
            };
            if !scope.activated(&music.settings, &music.pool).await {
                return Ok(session::denied());
            }
            let result = timeout(Duration::from_secs(3), music.handle(&ctx, &scope)).await;
            let reply = match result {
                Ok(Ok(reply)) => reply,
                _ => session::uncertain(),
            };
            Ok(if ctx.is_command() {
                reply
            } else {
                reply.update()
            })
        }
    });
    router.command(command(), handler.clone())?;
    router.button("music", handler)?;
    Ok(())
}

struct Music {
    settings: Arc<ServerSettings>,
    pool: AnyPool,
    pending: Pending<String>,
    client: Option<reqwest::Client>,
    endpoint: String,
    next: Mutex<Instant>,
}

#[derive(Deserialize)]
struct Response {
    recenttracks: History,
}

#[derive(Deserialize)]
struct History {
    track: Vec<Track>,
    #[serde(rename = "@attr")]
    stats: Stats,
}

#[derive(Deserialize)]
struct Stats {
    user: String,
    total: String,
}

#[derive(Deserialize)]
struct Track {
    name: String,
    artist: Artist,
    #[serde(rename = "@attr")]
    attributes: Option<Play>,
    date: Option<PlayedAt>,
}

#[derive(Deserialize)]
struct Artist {
    #[serde(rename = "#text")]
    name: String,
}

#[derive(Deserialize)]
struct Play {
    nowplaying: Option<String>,
}

#[derive(Deserialize)]
struct PlayedAt {
    uts: String,
}

fn valid(user: &str) -> bool {
    (1..=32).contains(&user.len())
        && user
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn label(text: &str) -> String {
    session::display(
        &text
            .chars()
            .filter(|c| {
                !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
            })
            .take(64)
            .collect::<String>(),
    )
}

fn note(body: &str) -> Reply {
    ui::note("Last.fm", body)
}

fn refresh(reply: Reply, revision: &str) -> Reply {
    reply
        .with_button(ui::button("music:refresh", tr("Refresh", "Aggiorna")))
        .with_button(ui::button(
            &format!("music:forget:{revision}"),
            tr("Forget profile", "Dimentica profilo"),
        ))
}

impl Music {
    async fn recent(&self, user: &str) -> Option<History> {
        let url = reqwest::Url::parse_with_params(
            &self.endpoint,
            [
                ("method", "user.getrecenttracks"),
                ("user", user),
                ("format", "json"),
                ("limit", "5"),
                ("api_key", self.settings.lastfm_key.as_deref()?),
            ],
        )
        .ok()?;
        let mut response = self.client.as_ref()?.get(url).send().await.ok()?;
        if response.status() != 200 || response.content_length().is_some_and(|s| s > LIMIT as u64) {
            return None;
        }
        let mut body = Vec::new();
        while let Some(part) = response.chunk().await.ok()? {
            if part.len() > LIMIT - body.len() {
                return None;
            }
            body.extend_from_slice(&part);
        }
        let history = serde_json::from_slice::<Response>(&body).ok()?.recenttracks;
        (history.stats.user.eq_ignore_ascii_case(user)
            && history.stats.total.parse::<u64>().is_ok())
        .then_some(history)
    }

    async fn handle(&self, ctx: &Context, scope: &Scope) -> sqlx::Result<Reply> {
        let server = scope.server.as_str();
        let person = scope.person.as_str();
        let action = ctx.name().unwrap_or_default();
        if let Some(revision) = action.strip_prefix("music:forget:") {
            let rows = sqlx::query("DELETE FROM listening_preferences WHERE server_id=$1 AND person_id=$2 AND revision=$3")
                .bind(server).bind(person).bind(revision).execute(&self.pool).await?;
            return Ok(if rows.rows_affected() == 1 {
                note(tr(
                    "Profile removed from this server. Your Last.fm account is unchanged.",
                    "Profilo rimosso da questo server. Il tuo account Last.fm non cambia.",
                ))
            } else {
                session::stale()
            });
        }
        if let Some(id) = action.strip_prefix("music:save:") {
            let Some(user) = self.pending.take(scope, id).await else {
                return Ok(session::stale());
            };
            let rows = sqlx::query("INSERT INTO listening_preferences(server_id,person_id,username,revision) VALUES($1,$2,$3,$4) ON CONFLICT (server_id,person_id) DO NOTHING")
                .bind(server).bind(person).bind(&user).bind(id).execute(&self.pool).await?;
            return Ok(if rows.rows_affected() == 1 {
                refresh(
                    note(&format!(
                        "{user}\n{}",
                        tr(
                            "Saved for /lastfm on this server.",
                            "Salvato per /lastfm su questo server."
                        )
                    )),
                    id,
                )
            } else {
                session::stale()
            });
        }
        if !matches!(action, "lastfm" | "music:refresh") {
            return Ok(session::stale());
        }
        let saved = sqlx::query_as::<_, (String,String)>(
            "SELECT username,revision FROM listening_preferences WHERE server_id=$1 AND person_id=$2")
            .bind(server).bind(person).fetch_optional(&self.pool).await?;
        let name = ctx
            .text_option("user")
            .map(str::trim)
            .or_else(|| saved.as_ref().map(|row| row.0.as_str()));
        let Some(user) = name.filter(|s| valid(s)) else {
            return Ok(note(tr(
                "Use /lastfm user:NAME to preview a public profile. Save it only if you want to.",
                "Usa /lastfm user:NAME per vedere un profilo pubblico. Scegli tu se salvarlo.",
            )));
        };
        // Reject bursts instead of queueing work past the interaction deadline.
        let busy = {
            let mut next = self.next.lock().await;
            let now = Instant::now();
            if now < *next {
                true
            } else {
                *next = now + Duration::from_millis(500);
                false
            }
        };
        let mut reply = if busy {
            note(tr(
                "Wait a moment before refreshing.",
                "Attendi un momento prima di aggiornare.",
            ))
        } else if let Some(history) = self.recent(user).await {
            let mut reply = history.view(user);
            if saved.is_none() && self.pending.offer(scope, ctx, user.to_owned()).await {
                reply = reply.with_button(ui::button(
                    &format!("music:save:{}", ctx.interaction_id()),
                    tr("Save for this server", "Salva per questo server"),
                ));
            }
            reply
        } else {
            note(tr(
                "Can't read these listens. Check the username and privacy settings or try later.",
                "Ascolti non disponibili. Controlla il nome e la privacy del profilo o riprova più tardi.",
            ))
        };
        if let Some((ref current, ref revision)) = saved
            && current.eq_ignore_ascii_case(user)
        {
            reply = refresh(reply, revision);
        }
        Ok(reply)
    }
}

impl History {
    fn view(&self, user: &str) -> Reply {
        let mut card = Card::new()
            .title(format!("Last.fm · {user}"))
            .url(&format!("https://www.last.fm/user/{user}"))
            .expect("validated username")
            .footer(format!(
                "{} · {}",
                tr("Total scrobbles", "Ascolti totali"),
                self.stats.total
            ));
        if self.track.is_empty() {
            card = card.text(tr("No recent tracks.", "Nessun ascolto recente."));
        }
        for track in self.track.iter().take(5) {
            let when = if track
                .attributes
                .as_ref()
                .and_then(|a| a.nowplaying.as_deref())
                == Some("true")
            {
                tr("Now playing", "In ascolto").to_owned()
            } else if let Some(ts) = track
                .date
                .as_ref()
                .and_then(|d| d.uts.parse::<i64>().ok())
                .filter(|ts| *ts > 0 && *ts <= session::now())
            {
                session::age(ts)
            } else {
                tr("Recent tracks", "Ascolti recenti").to_owned()
            };
            card = card.field(
                when,
                format!("{} · {}", label(&track.name), label(&track.artist.name)),
            );
        }
        ui::private(card)
    }
}
