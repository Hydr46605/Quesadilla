use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::time::{Instant, interval, sleep_until, timeout};
use torero::ids::{MatadorId, ServerId};
use torero::interactions::InteractionToken;
use torero::{Client, Context, Reply};

const LIFETIME: Duration = Duration::from_secs(300);
const CAPACITY: usize = 512;

#[derive(Clone, Default)]
pub(crate) struct Navigation(Arc<OnceLock<mpsc::Sender<Page>>>);

#[derive(PartialEq, Eq, Hash)]
struct Viewer(ServerId, MatadorId, MatadorId);

struct Page {
    viewer: Viewer,
    answer: Answer,
}

struct Answer {
    created: Instant,
    id: MatadorId,
    token: InteractionToken,
}

impl Navigation {
    pub(super) fn start(&self, client: Client) {
        let (tx, rx) = mpsc::channel(64);
        self.0.set(tx).expect("one navigation queue per listener");
        tokio::spawn(retire_pages(client, rx));
    }

    // Only disposable, private navigation pages belong here. Never track a
    // public panel, a receipt, a form, or an update to an existing message.
    pub(super) fn show(&self, ctx: &Context, reply: Reply) -> Reply {
        if !reply.is_private() {
            return reply;
        }
        let ids = ctx.ids();
        if let (Some(queue), Some(server), Some(channel), Some(person)) = (
            self.0.get(),
            &ids.server_id,
            &ids.channel_id,
            &ids.person_id,
        ) {
            let page = Page {
                viewer: Viewer(server.clone(), channel.clone(), person.clone()),
                answer: Answer {
                    created: Instant::now(),
                    id: ctx.interaction_id().clone(),
                    token: ctx.event().token.clone(),
                },
            };
            // A fresh private answer can't be removed by withdrawing the previous one.
            let _ = queue.try_send(page);
            return reply;
        }
        if ctx.is_component() {
            reply.update()
        } else {
            reply
        }
    }
}

async fn retire_pages(client: Client, mut queue: mpsc::Receiver<Page>) {
    let mut active = HashMap::<Viewer, Answer>::new();
    let mut sweep = interval(Duration::from_secs(15));
    loop {
        let page = tokio::select! {
            _ = sweep.tick() => {
                active.retain(|_, a| a.created.elapsed() < LIFETIME);
                continue;
            }
            next = queue.recv() => match next {
                Some(page) => page,
                None => break,
            }
        };
        if active.len() >= CAPACITY && !active.contains_key(&page.viewer) {
            continue;
        }
        let created = page.answer.created;
        let id = page.answer.id.clone();
        let Some(old) = active.insert(page.viewer, page.answer) else {
            continue;
        };
        if old.id == id || old.created.elapsed() >= LIFETIME {
            continue;
        }
        // Give Torero's answer priority. A failed withdrawal leaves only a
        // dismissible private page; it must never stall the next interaction.
        sleep_until(created + Duration::from_millis(500)).await;
        let withdraw = client.withdraw_interaction_answer(&old.id, &old.token);
        if !matches!(timeout(Duration::from_secs(2), withdraw).await, Ok(Ok(()))) {
            tracing::debug!("previous private navigation page could not be withdrawn");
        }
    }
}
