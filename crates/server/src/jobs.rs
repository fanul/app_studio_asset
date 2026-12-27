//! Work that outlasts a request. Writing a long film takes minutes, so the request that
//! starts it gets a job id back at once and the page asks how the job is doing.
//!
//! Jobs live in memory: a restart forgets them, and what they made is in the library.

use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A finished job is kept this long for the page to collect its result.
const KEEP_FINISHED: Duration = Duration::from_secs(3600);

#[derive(Clone, Serialize)]
pub struct Job {
    pub id: String,
    pub kind: &'static str,
    /// What the job is doing now, in the job's own words (`plan`, `chapters`...).
    pub stage: String,
    pub done: usize,
    pub total: usize,
    pub tokens: u64,
    pub elapsed_ms: u64,
    pub finished: bool,
    /// What the job made, as the API would have answered a request for it.
    pub result: Option<Value>,
    /// Why it failed: `{ code, message, issues }`.
    pub error: Option<Value>,
    #[serde(skip)]
    started: Instant,
    #[serde(skip)]
    ended: Option<Instant>,
}

#[derive(Default)]
pub struct Jobs {
    jobs: Mutex<HashMap<String, Job>>,
}

impl Jobs {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Job>> {
        self.jobs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn start(&self, kind: &'static str) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        let mut jobs = self.lock();
        jobs.retain(|_, job| {
            job.ended
                .is_none_or(|ended| ended.elapsed() < KEEP_FINISHED)
        });
        jobs.insert(
            id.clone(),
            Job {
                id: id.clone(),
                kind,
                stage: "starting".to_string(),
                done: 0,
                total: 0,
                tokens: 0,
                elapsed_ms: 0,
                finished: false,
                result: None,
                error: None,
                started: Instant::now(),
                ended: None,
            },
        );
        id
    }

    pub fn progress(&self, id: &str, stage: &str, done: usize, total: usize, tokens: u64) {
        if let Some(job) = self.lock().get_mut(id) {
            job.stage = stage.to_string();
            job.done = done;
            job.total = total;
            // Chapters finish out of order, so the count only ever goes up.
            job.tokens = job.tokens.max(tokens);
        }
    }

    pub fn finish(&self, id: &str, outcome: Result<Value, Value>) {
        if let Some(job) = self.lock().get_mut(id) {
            job.finished = true;
            job.ended = Some(Instant::now());
            job.elapsed_ms = job.started.elapsed().as_millis() as u64;
            match outcome {
                Ok(result) => job.result = Some(result),
                Err(error) => job.error = Some(error),
            }
        }
    }

    pub fn get(&self, id: &str) -> Option<Job> {
        let mut job = self.lock().get(id).cloned()?;
        if !job.finished {
            job.elapsed_ms = job.started.elapsed().as_millis() as u64;
        }
        Some(job)
    }
}
