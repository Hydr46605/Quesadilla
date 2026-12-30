use std::collections::HashMap;

use tokio::sync::Mutex;
use tokio::time::Instant;
use torero::components::{Card, Form, FormField};

use super::*;

#[derive(Clone)]
struct Challenge {
    channel: MatadorId,
    id: MatadorId,
    revision: i64,
    code: String,
    picture: Option<String>,
    attempts: u8,
    images: u8,
    until: Instant,
}

#[derive(Default)]
pub(in crate::app::guard) struct Challenges(Mutex<HashMap<(ServerId, MatadorId), Challenge>>);

enum Answer {
    Correct,
    Retry(Reply),
    Invalid,
}

fn wait() -> Reply {
    ui::note(
        tr("Verification", "Verifica"),
        tr(
            "Wait 2 minutes or ask staff for help.",
            "Attendi 2 minuti o chiedi aiuto allo staff.",
        ),
    )
}

impl Challenge {
    fn card(&self) -> Reply {
        let Some(key) = &self.picture else {
            return session::stale();
        };
        let card = Card::new()
            .title(tr("Enter the code", "Inserisci il codice"))
            .text(tr(
                "6 characters · 2 minutes. Upper or lower case.",
                "6 caratteri · 2 minuti. Maiuscole o minuscole.",
            ))
            .footer(format!(
                "{}: {}",
                tr("Attempts left", "Tentativi rimasti"),
                self.attempts
            ));
        let Ok(card) = card.picture(key) else {
            return session::stale();
        };
        let mut reply = ui::private(card).with_button(ui::primary(
            &format!("verify:type:{}", self.id),
            tr("Enter the code", "Inserisci il codice"),
        ));
        if self.images < 3 {
            reply = reply.with_button(ui::button(
                &format!("verify:refresh:{}", self.revision),
                tr("New image", "Nuova immagine"),
            ));
        }
        reply.with_button(ui::button(
            "verify:help",
            tr("How it works", "Come funziona"),
        ))
    }
}

impl Challenges {
    // An older card may still be visible after a wrong answer or a refresh.
    async fn resume(&self, scope: &Scope, revision: i64) -> Option<Reply> {
        let entries = self.0.lock().await;
        let entry = entries.get(&(scope.server.clone(), scope.person.clone()))?;
        if entry.channel != scope.channel
            || entry.revision != revision
            || entry.until <= Instant::now()
        {
            return None;
        }
        if entry.attempts == 0 {
            return Some(wait());
        }
        entry.picture.as_ref().map(|_| entry.card())
    }

    async fn start(&self, ctx: &Context, scope: &Scope, revision: i64, client: &Client) -> Reply {
        let key = (scope.server.clone(), scope.person.clone());
        let id = ctx.interaction_id();
        let now = Instant::now();
        let mut entries = self.0.lock().await;
        entries.retain(|_, entry| entry.until > now);
        let previous = entries.get(&key).cloned();
        let (images, attempts, until) = if let Some(old) = &previous {
            if old.images >= 3 || old.attempts == 0 {
                return wait();
            }
            if old.picture.is_none() && old.revision == revision && old.channel == scope.channel {
                return ui::note(
                    tr("Verification", "Verifica"),
                    tr(
                        "Give Matador a moment before trying again.",
                        "Attendi un momento prima di riprovare.",
                    ),
                );
            }
            (old.images + 1, old.attempts, old.until)
        } else {
            if entries.len() >= 256
                || entries
                    .keys()
                    .filter(|(server, _)| server == &scope.server)
                    .count()
                    >= 64
            {
                return wait();
            }
            (1, 3, now + Duration::from_secs(120))
        };
        entries.insert(
            key.clone(),
            Challenge {
                channel: scope.channel.clone(),
                id: id.clone(),
                revision,
                attempts,
                images,
                until,
                code: String::new(),
                picture: None,
            },
        );
        drop(entries);
        // A failed generation or upload restores the prior usable challenge.
        // Server-side trouble must not consume the member's image budget.
        let generated = tokio::task::spawn_blocking(image::generate).await;
        let Ok(Ok((code, bytes))) = generated else {
            let mut entries = self.0.lock().await;
            if entries
                .get(&key)
                .is_some_and(|entry| entry.id == *id && entry.picture.is_none())
            {
                match previous.clone() {
                    Some(old) => entries.insert(key.clone(), old),
                    None => entries.remove(&key),
                };
            }
            return session::uncertain();
        };
        let media = timeout(Duration::from_secs(2), client.upload_avatar(bytes)).await;
        let Ok(Ok(media)) = media else {
            let mut entries = self.0.lock().await;
            if entries
                .get(&key)
                .is_some_and(|entry| entry.id == *id && entry.picture.is_none())
            {
                match previous {
                    Some(old) => entries.insert(key.clone(), old),
                    None => entries.remove(&key),
                };
            }
            drop(entries);
            return ui::note(
                tr("Verification", "Verifica"),
                tr("Image unavailable.", "Immagine non disponibile."),
            )
            .with_button(ui::button(
                &format!("verify:begin:{revision}"),
                tr("Retry", "Riprova"),
            ));
        };
        let mut entries = self.0.lock().await;
        let Some(entry) = entries
            .get_mut(&key)
            .filter(|e| e.id == *id && e.until > Instant::now())
        else {
            drop(entries);
            return self
                .resume(scope, revision)
                .await
                .unwrap_or_else(|| retry(revision));
        };
        entry.code = code;
        entry.picture = Some(media.as_str().into());
        entry.card()
    }

    async fn respond(&self, ctx: &Context, scope: &Scope, revision: i64, nonce: &str) -> Answer {
        let mut entries = self.0.lock().await;
        let Some(entry) = entries.get_mut(&(scope.server.clone(), scope.person.clone())) else {
            return Answer::Invalid;
        };
        if entry.channel != scope.channel
            || entry.id.as_str() != nonce
            || entry.revision != revision
            || entry.picture.is_none()
            || entry.attempts == 0
            || entry.until <= Instant::now()
        {
            return Answer::Invalid;
        }
        if ctx.kind() == Some(InteractionKind::Button) {
            let title = tr("Enter the code", "Inserisci il codice");
            let field = FormField::new(ui::component("answer"), title, false).expect("code field");
            let form = Form::new(
                ui::component(&format!("verify:answer:{nonce}")),
                title,
                vec![field],
            )
            .expect("code form");
            return Answer::Retry(Reply::default().with_form(form));
        }
        // Consume the form nonce even on a wrong answer; only the new card can retry.
        entry.id = ctx.interaction_id().clone();
        if ctx
            .text_option("answer")
            .is_some_and(|s| s.trim().eq_ignore_ascii_case(&entry.code))
        {
            entries.remove(&(scope.server.clone(), scope.person.clone()));
            return Answer::Correct;
        }
        entry.attempts -= 1;
        Answer::Retry(if entry.attempts == 0 {
            wait()
        } else {
            entry
                .card()
                .with_content(tr("Incorrect code.", "Codice errato."))
        })
    }
}

fn retry(revision: i64) -> Reply {
    ui::note(
        tr("Verification", "Verifica"),
        tr(
            "This code is no longer active.",
            "Questo codice non è più attivo.",
        ),
    )
    .with_button(ui::primary(
        &format!("verify:begin:{revision}"),
        tr("New image", "Nuova immagine"),
    ))
}

impl Guard {
    pub(super) async fn solve(
        &self,
        ctx: &Context,
        scope: &Scope,
        policy: Policy,
        op: &str,
        nonce: &str,
    ) -> Result<Reply> {
        let paused = || {
            ui::note(
                tr("Verification", "Verifica"),
                tr(
                    "Verification paused or role changed.",
                    "Verifica in pausa o ruolo modificato.",
                ),
            )
        };
        let Some(role) = &policy.role else {
            return Ok(paused());
        };
        if !self.valid_role(scope, &policy).await? {
            return Ok(paused().with_button(ui::button(
                &format!("verify:begin:{}", policy.revision),
                tr("Retry", "Riprova"),
            )));
        }
        if frozen(&self.pool, &scope.server).await? {
            return Ok(raid::paused());
        }
        let eligible = || {
            self.snapshot(scope).is_some_and(|s| {
                s.member_is_bot(&scope.person) == Some(false)
                    && s.member_roles(&scope.person)
                        .is_some_and(|held| !held.contains(role))
            })
        };
        if !eligible() {
            return Ok(ui::note(
                tr("Verification", "Verifica"),
                tr(
                    "Already verified or member details unavailable.",
                    "Verifica già completata o dati del membro non disponibili.",
                ),
            ));
        }
        match (op, ctx.kind()) {
            ("begin" | "refresh", Some(InteractionKind::Button))
                if nonce.parse() == Ok(policy.revision) =>
            {
                if op == "begin"
                    && let Some(reply) = self.challenges.resume(scope, policy.revision).await
                {
                    return Ok(reply);
                }
                return Ok(self
                    .challenges
                    .start(ctx, scope, policy.revision, &self.client)
                    .await);
            }
            ("begin" | "refresh", Some(InteractionKind::Button))
                if nonce.parse::<i64>().is_ok() =>
            {
                return Ok(self.panel(scope, &policy).private());
            }
            ("type", Some(InteractionKind::Button)) | ("answer", Some(InteractionKind::Form)) => {}
            _ => return Ok(session::stale()),
        }
        match self
            .challenges
            .respond(ctx, scope, policy.revision, nonce)
            .await
        {
            Answer::Retry(reply) => {
                if ctx.kind() == Some(InteractionKind::Form) {
                    let event = ctx.interaction_id().as_str();
                    if !audit::reserve(&self.pool, scope, event, "verify.answer", role.as_str(), "")
                        .await?
                    {
                        return Ok(session::stale());
                    }
                    audit::finish(&self.pool, &scope.server, event, role.as_str(), "refused")
                        .await?;
                    self.settings
                        .logbook
                        .staff(scope, Event::Failed, None, "verify.refused");
                }
                return Ok(reply);
            }
            Answer::Invalid => {
                return Ok(self
                    .challenges
                    .resume(scope, policy.revision)
                    .await
                    .unwrap_or_else(|| retry(policy.revision)));
            }
            Answer::Correct => {}
        }
        let event = ctx.interaction_id().as_str();
        if !audit::reserve(&self.pool, scope, event, "verify", role.as_str(), "").await? {
            return Ok(session::stale());
        }
        let status = if Policy::load(&self.pool, &scope.server).await? != policy
            || frozen(&self.pool, &scope.server).await?
            || !self.valid_role(scope, &policy).await?
            || !eligible()
        {
            "blocked"
        } else {
            audit::outcome(
                self.client
                    .server(&scope.server)
                    .member(scope.person.clone())
                    .grant_role(role)
                    .await,
            )
        };
        audit::finish(&self.pool, &scope.server, event, role.as_str(), status).await?;
        let kind = if status == "ok" {
            Event::Verified
        } else {
            Event::Failed
        };
        self.settings.logbook.staff(scope, kind, Some(role), status);
        if status == "ok" {
            return Ok(ui::scene(
                tr("You're in!", "Ci sei!"),
                &format!(
                    "{}: {}",
                    tr(
                        "Verification complete. Role assigned",
                        "Verifica completata. Ruolo assegnato"
                    ),
                    session::display(&policy.name)
                ),
                self.settings.verified_scene(),
            ));
        }
        Ok(ui::note(
            audit::label(status),
            tr(
                "Ask staff to check my role permissions.",
                "Chiedi allo staff di controllare i permessi del mio ruolo.",
            ),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn submit(id: &str, answer: &str) -> Context {
        Context::new(serde_json::from_value(json!({"id":id,"kind":"form","name":"verify:answer",
            "token":"fixture","server_id":"10","person_id":"20","channel_id":"30","options":{"answer":answer}})).unwrap())
    }

    #[tokio::test]
    async fn image_is_private_bound_to_one_member_channel_and_revision_and_single_use() {
        let http = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/v1/media"))
            .and(header("content-type", "image/png"))
            .respond_with(ResponseTemplate::new(201).set_body_json("u-proof"))
            .expect(1)
            .mount(&http)
            .await;
        let client = Client::with_origin(
            torero::Url::parse(&http.uri()).unwrap(),
            torero::BotToken::parse("fixture").unwrap(),
        )
        .unwrap();
        let state = Challenges::default();
        let scope = Scope {
            server: ServerId::parse("10").unwrap(),
            person: MatadorId::parse("20").unwrap(),
            channel: MatadorId::parse("30").unwrap(),
            admin: false,
        };
        let reply = state.start(&submit("1", ""), &scope, 7, &client).await;
        let wire = serde_json::to_value(reply).unwrap();
        assert_eq!(wire["private"], true);
        assert_eq!(wire["cards"][0]["picture"], "u-proof");
        let image = &http.received_requests().await.unwrap()[0].body;
        let reader = png::Decoder::new(std::io::Cursor::new(image))
            .read_info()
            .unwrap();
        assert_eq!(reader.info().size(), (540, 144));
        let key = (scope.server.clone(), scope.person.clone());
        let answer = state.0.lock().await[&key].code.clone();
        assert_eq!(answer.len(), 6);
        assert!(!wire.to_string().contains(&answer));
        let correct = submit("2", &answer.to_ascii_lowercase());
        for field in ["channel", "person", "server"] {
            let mut other = scope.clone();
            match field {
                "channel" => other.channel = MatadorId::parse("31").unwrap(),
                "person" => other.person = MatadorId::parse("21").unwrap(),
                _ => other.server = ServerId::parse("11").unwrap(),
            }
            assert!(matches!(
                state.respond(&correct, &other, 7, "1").await,
                Answer::Invalid
            ));
        }
        assert!(matches!(
            state.respond(&correct, &scope, 8, "1").await,
            Answer::Invalid
        ));
        assert!(matches!(
            state.respond(&submit("3", "bad"), &scope, 7, "1").await,
            Answer::Retry(_)
        ));
        assert!(matches!(
            state.respond(&correct, &scope, 7, "1").await,
            Answer::Invalid
        ));
        let resumed = serde_json::to_value(state.resume(&scope, 7).await.unwrap()).unwrap();
        assert_eq!(resumed["buttons"][0]["id"], "verify:type:3");
        assert_eq!(resumed["buttons"][1]["id"], "verify:refresh:7");
        assert!(state.resume(&scope, 8).await.is_none());
        assert!(matches!(
            state.respond(&correct, &scope, 7, "3").await,
            Answer::Correct
        ));
        assert!(matches!(
            state.respond(&correct, &scope, 7, "3").await,
            Answer::Invalid
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn retries_never_extend_expiry_or_reset_the_budget() {
        let state = Challenges::default();
        let scope = Scope {
            server: ServerId::parse("10").unwrap(),
            person: MatadorId::parse("20").unwrap(),
            channel: MatadorId::parse("30").unwrap(),
            admin: false,
        };
        let key = (scope.server.clone(), scope.person.clone());
        state.0.lock().await.insert(
            key.clone(),
            Challenge {
                channel: scope.channel.clone(),
                id: MatadorId::parse("1").unwrap(),
                revision: 7,
                attempts: 3,
                images: 1,
                until: Instant::now() + Duration::from_secs(120),
                code: "TEST".into(),
                picture: Some("u-proof".into()),
            },
        );
        for n in 1..=3 {
            assert!(matches!(
                state
                    .respond(
                        &submit(&(n + 1).to_string(), "bad"),
                        &scope,
                        7,
                        &n.to_string()
                    )
                    .await,
                Answer::Retry(_)
            ));
        }
        assert!(matches!(
            state.respond(&submit("5", "TEST"), &scope, 7, "4").await,
            Answer::Invalid
        ));
        state.0.lock().await.get_mut(&key).unwrap().attempts = 1;
        tokio::time::advance(Duration::from_secs(120)).await;
        assert!(state.resume(&scope, 7).await.is_none());
        assert_eq!(
            serde_json::to_value(retry(7)).unwrap()["buttons"][0]["id"],
            "verify:begin:7"
        );
        assert!(matches!(
            state.respond(&submit("6", "TEST"), &scope, 7, "4").await,
            Answer::Invalid
        ));
    }
}
