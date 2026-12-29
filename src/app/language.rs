use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use sqlx::AnyPool;
use tokio::time::timeout;
use torero::ids::ServerId;
use torero::{Context, Reply, Result};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Language {
    #[default]
    English,
    Italian,
}

tokio::task_local! {
    static CURRENT: Language;
}

pub(crate) fn tr<'a>(english: &'a str, italian: &'a str) -> &'a str {
    match Language::current() {
        Language::English => english,
        Language::Italian => italian,
    }
}

impl Language {
    pub fn current() -> Self {
        CURRENT.try_with(|lang| *lang).unwrap_or_default()
    }

    pub async fn scope<F: Future>(self, future: F) -> F::Output {
        CURRENT.scope(self, future).await
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Italian => "it",
        }
    }
}

// Commands are registered before the listener opens storage. Offline registration
// and direct messages never need a database connection.
#[derive(Clone, Default)]
pub(crate) struct Languages(Arc<OnceLock<AnyPool>>);

type Answer = Pin<Box<dyn Future<Output = Result<Reply>> + Send>>;

impl Languages {
    pub fn attach(&self, pool: AnyPool) {
        self.0.set(pool).expect("one settings pool per listener");
    }

    async fn lookup(&self, server: Option<&ServerId>) -> Language {
        let (Some(pool), Some(id)) = (self.0.get(), server) else {
            return Language::English;
        };
        let query = sqlx::query_scalar::<_, String>(
            "SELECT language FROM server_language WHERE server_id = $1",
        )
        .bind(id.as_str())
        .fetch_optional(pool);
        match timeout(Duration::from_millis(250), query).await {
            Ok(Ok(Some(code))) if code == "it" => Language::Italian,
            _ => Language::English,
        }
    }

    pub fn wrap<F, Fut>(&self, handle: F) -> impl Fn(Context) -> Answer + Clone + use<F, Fut>
    where
        F: Fn(Context) -> Fut + Send + Sync + Clone + 'static,
        Fut: Future<Output = Result<Reply>> + Send + 'static,
    {
        let languages = self.clone();
        move |ctx| {
            let languages = languages.clone();
            let handle = handle.clone();
            Box::pin(async move {
                let lang = languages.lookup(ctx.ids().server_id.as_ref()).await;
                lang.scope(async move { handle(ctx).await }).await
            })
        }
    }
}
