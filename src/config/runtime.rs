use super::EnvironmentValues;
use crate::error::{QuesadillaError, Result};

pub(super) const WORKERS: &str = "MATADOR_WORKERS";
pub(super) const QUEUE: &str = "MATADOR_QUEUE_CAPACITY";
pub(super) const CACHE: &str = "MATADOR_CACHE_ENTRIES";

#[derive(Clone, Copy, Debug)]
pub struct RuntimeSettings {
    workers: usize,
    queue_capacity: usize,
    cache_entries: Option<usize>,
}

impl RuntimeSettings {
    pub(super) fn parse(input: &EnvironmentValues<'_>) -> Result<Self> {
        Ok(Self {
            workers: limit(WORKERS, input.workers, 64)?.unwrap_or(8),
            queue_capacity: limit(QUEUE, input.queue_capacity, 1024)?.unwrap_or(64),
            cache_entries: limit(CACHE, input.cache_entries, 100_000)?,
        })
    }

    pub fn workers(self) -> usize {
        self.workers
    }

    pub fn queue_capacity(self) -> usize {
        self.queue_capacity
    }

    pub fn cache_entries(self) -> Option<usize> {
        self.cache_entries
    }
}

fn limit(name: &'static str, value: Option<&str>, max: usize) -> Result<Option<usize>> {
    let Some(raw) = value else { return Ok(None) };
    let parsed = raw.parse::<usize>().ok().filter(|n| (1..=max).contains(n));
    if parsed.is_none() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(QuesadillaError::InvalidConfiguration {
            name,
            reason: format!("expected decimal digits in 1..={max}"),
        });
    }
    Ok(parsed)
}
