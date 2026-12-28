use std::sync::Arc;

use futures_util::FutureExt;
use tokio::sync::{Mutex, mpsc};
use tokio::task::JoinSet;
use tokio::time::{Duration, Instant};

use crate::app::interaction_router::InteractionRouter;
use crate::matador::client::MatadorClient;
use crate::matador::events::InteractionEvent;

const WORKER_COUNT: usize = 8;
const QUEUE_CAPACITY: usize = 64;
const TOTAL_INTERACTION_BUDGET: Duration = Duration::from_millis(4_500);
const ANSWER_RESERVE: Duration = Duration::from_secs(1);
const SHUTDOWN_GRACE: Duration = Duration::from_secs(1);

type SharedReceiver = Arc<Mutex<mpsc::Receiver<InteractionJob>>>;

struct InteractionJob {
    interaction: Box<InteractionEvent>,
    arrived_at: Instant,
}

struct InteractionBudget {
    handler_deadline: Instant,
    answer_deadline: Instant,
}

pub struct InteractionWorkers {
    sender: mpsc::Sender<InteractionJob>,
    tasks: JoinSet<()>,
}

impl InteractionWorkers {
    pub fn new(client: MatadorClient, router: Arc<InteractionRouter>) -> Self {
        Self::with_limits(client, router, WORKER_COUNT, QUEUE_CAPACITY)
    }

    fn with_limits(
        client: MatadorClient,
        router: Arc<InteractionRouter>,
        worker_count: usize,
        queue_capacity: usize,
    ) -> Self {
        let (sender, receiver) = mpsc::channel(queue_capacity);
        let receiver = Arc::new(Mutex::new(receiver));
        let mut tasks = JoinSet::new();
        for _ in 0..worker_count {
            tasks.spawn(run_worker(receiver.clone(), client.clone(), router.clone()));
        }
        Self { sender, tasks }
    }

    pub async fn submit(&self, interaction: Box<InteractionEvent>) -> bool {
        self.sender
            .send(InteractionJob {
                interaction,
                arrived_at: Instant::now(),
            })
            .await
            .is_ok()
    }

    pub async fn shutdown(self) {
        let Self { sender, mut tasks } = self;
        drop(sender);
        let draining = async {
            while let Some(outcome) = tasks.join_next().await {
                if let Err(error) = outcome {
                    tracing::warn!(error = %error, "interaction worker failed");
                }
            }
        };
        if tokio::time::timeout(SHUTDOWN_GRACE, draining)
            .await
            .is_err()
        {
            tracing::warn!("interaction worker shutdown timed out; aborting remaining work");
            tasks.abort_all();
            while let Some(outcome) = tasks.join_next().await {
                if let Err(error) = outcome
                    && !error.is_cancelled()
                {
                    tracing::warn!(error = %error, "interaction worker failed during abort");
                }
            }
        }
    }
}

async fn run_worker(
    receiver: SharedReceiver,
    client: MatadorClient,
    router: Arc<InteractionRouter>,
) {
    loop {
        let job = {
            let mut receiver = receiver.lock().await;
            receiver.recv().await
        };
        let Some(job) = job else {
            return;
        };
        let interaction_id = job.interaction.id.clone();
        let outcome = std::panic::AssertUnwindSafe(process_interaction_job(job, &client, &router))
            .catch_unwind()
            .await;
        if outcome.is_err() {
            tracing::error!(
                interaction_id = %interaction_id,
                "interaction handler panicked; worker continues with the next interaction"
            );
        }
    }
}

async fn process_interaction_job(
    job: InteractionJob,
    client: &MatadorClient,
    router: &InteractionRouter,
) {
    let interaction = job.interaction;
    let Some(budget) = interaction_budget(job.arrived_at, Instant::now()) else {
        tracing::warn!(
            interaction_id = %interaction.id,
            "interaction expired before its handler could start"
        );
        return;
    };
    let routing = router.route(&interaction);
    let response = match tokio::time::timeout_at(budget.handler_deadline, routing).await {
        Ok(response) => response,
        Err(_) => {
            tracing::warn!(
                interaction_id = %interaction.id,
                "interaction handler exceeded its deadline"
            );
            return;
        }
    };
    let answering = client.answer_interaction(&interaction.id, &interaction.token, &response);
    match tokio::time::timeout_at(budget.answer_deadline, answering).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => tracing::warn!(
            error = %error,
            interaction_id = %interaction.id,
            "could not answer the interaction"
        ),
        Err(_) => tracing::warn!(
            interaction_id = %interaction.id,
            "interaction answer exceeded its deadline"
        ),
    }
}

fn interaction_budget(arrived_at: Instant, now: Instant) -> Option<InteractionBudget> {
    let handler_deadline = arrived_at + TOTAL_INTERACTION_BUDGET - ANSWER_RESERVE;
    if now >= handler_deadline {
        return None;
    }
    Some(InteractionBudget {
        handler_deadline,
        answer_deadline: arrived_at + TOTAL_INTERACTION_BUDGET,
    })
}

#[cfg(test)]
mod tests;
