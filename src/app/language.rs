use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use sqlx::AnyPool;
use tokio::time::timeout;
use torero::ids::ServerId;
use torero::{Context, Reply, Result};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Language {
    #[default]
    English,
    Italian,
    Spanish,
    Japanese,
    Chinese,
    Hindi,
    Russian,
    Ukrainian,
}

type Catalog = HashMap<String, String>;

macro_rules! catalog {
    ($file:literal) => {{
        static LABELS: OnceLock<Catalog> = OnceLock::new();
        LABELS.get_or_init(|| {
            serde_json::from_str(include_str!(concat!("../../locales/", $file, ".json")))
                .expect("validated translation catalog")
        })
    }};
}

tokio::task_local! {
    static CURRENT: Language;
}

pub(crate) fn tr<'a>(english: &'a str, italian: &'a str) -> &'a str {
    match Language::current() {
        Language::English => english,
        Language::Italian => italian,
        other => other
            .catalog()
            .and_then(|c| c.get(english))
            .map_or(english, String::as_str),
    }
}

impl Language {
    pub const ALL: [Self; 8] = [
        Self::English,
        Self::Italian,
        Self::Spanish,
        Self::Japanese,
        Self::Chinese,
        Self::Hindi,
        Self::Russian,
        Self::Ukrainian,
    ];

    pub fn parse(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|lang| lang.code() == code)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Italian => "Italiano",
            Self::Spanish => "Español",
            Self::Japanese => "日本語",
            Self::Chinese => "简体中文",
            Self::Hindi => "हिन्दी",
            Self::Russian => "Русский",
            Self::Ukrainian => "Українська",
        }
    }

    fn catalog(self) -> Option<&'static Catalog> {
        Some(match self {
            Self::English | Self::Italian => return None,
            Self::Spanish => catalog!("es"),
            Self::Japanese => catalog!("ja"),
            Self::Chinese => catalog!("zh"),
            Self::Hindi => catalog!("hi"),
            Self::Russian => catalog!("ru"),
            Self::Ukrainian => catalog!("uk"),
        })
    }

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
            Self::Spanish => "es",
            Self::Japanese => "ja",
            Self::Chinese => "zh",
            Self::Hindi => "hi",
            Self::Russian => "ru",
            Self::Ukrainian => "uk",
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

    pub(in crate::app) async fn lookup(&self, server: Option<&ServerId>) -> Language {
        let (Some(pool), Some(id)) = (self.0.get(), server) else {
            return Language::English;
        };
        let query = sqlx::query_scalar::<_, String>(
            "SELECT language FROM server_language WHERE server_id = $1",
        )
        .bind(id.as_str())
        .fetch_optional(pool);
        match timeout(Duration::from_millis(250), query).await {
            Ok(Ok(Some(code))) => Language::parse(&code).unwrap_or_default(),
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

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn each_supported_locale_has_the_same_nonempty_vocabulary() {
        let mut sets = Language::ALL
            .into_iter()
            .filter_map(Language::catalog)
            .map(|labels| {
                assert!(labels.values().all(|v| !v.trim().is_empty()));
                labels.keys().collect::<HashSet<_>>()
            });
        let first = sets.next().unwrap();
        assert!(!first.is_empty());
        assert!(sets.all(|keys| keys == first));
        for lang in Language::ALL {
            assert_eq!(Language::parse(lang.code()), Some(lang));
        }
        assert_eq!(Language::parse("unknown"), None);
    }

    #[tokio::test]
    async fn missing_or_unavailable_preferences_do_not_leak_the_previous_language() {
        let languages = Languages::default();
        let server = ServerId::parse("10").unwrap();
        assert_eq!(languages.lookup(Some(&server)).await, Language::English);
        sqlx::any::install_default_drivers();
        let pool = sqlx::any::AnyPoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::raw_sql(
            "CREATE TABLE server_language (server_id TEXT, language TEXT);
             INSERT INTO server_language VALUES ('10', 'ja'), ('11', 'unknown');",
        )
        .execute(&pool)
        .await
        .unwrap();
        languages.attach(pool.clone());
        assert_eq!(languages.lookup(Some(&server)).await, Language::Japanese);
        assert_eq!(languages.lookup(None).await, Language::English);
        for id in ["11", "12"] {
            let other = ServerId::parse(id).unwrap();
            assert_eq!(languages.lookup(Some(&other)).await, Language::English);
        }
        let connection = pool.acquire().await.unwrap();
        assert_eq!(languages.lookup(Some(&server)).await, Language::English);
        drop(connection);
        assert_eq!(languages.lookup(Some(&server)).await, Language::Japanese);
    }

    #[tokio::test]
    async fn migration_preserves_both_previous_languages_and_rejects_unknown_codes() {
        let mut db = sqlx::SqlitePool::connect("sqlite::memory:")
            .await
            .unwrap()
            .acquire()
            .await
            .unwrap();
        sqlx::raw_sql(include_str!("../../migrations/0004_server_language.sql"))
            .execute(&mut *db)
            .await
            .unwrap();
        sqlx::query("INSERT INTO server_language VALUES ('1','it'),('2','en')")
            .execute(&mut *db)
            .await
            .unwrap();
        sqlx::raw_sql(include_str!("../../migrations/0011_server_languages.sql"))
            .execute(&mut *db)
            .await
            .unwrap();
        let rows = sqlx::query_as::<_, (String, String)>(
            "SELECT server_id,language FROM server_language ORDER BY server_id",
        )
        .fetch_all(&mut *db)
        .await
        .unwrap();
        assert_eq!(rows, [("1".into(), "it".into()), ("2".into(), "en".into())]);
        assert!(
            sqlx::query("INSERT INTO server_language VALUES ('3','xx')")
                .execute(&mut *db)
                .await
                .is_err()
        );
    }
}
