//! What writes a dictation: the cleanup model on this device, with how long
//! it stays loaded, or a provider.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use super::POLL;
use crate::cleanup::{self, Cleaner, Task};
use crate::models::CleanupModel;
use crate::notes::{Provider, Thinking};
use crate::pipeline::Models;

/// The cleanup model on this device. Only one is loaded at a time.
#[derive(Default)]
pub(super) struct DeviceWriter {
    loaded: Option<(CleanupModel, Box<dyn Cleaner>)>,
    /// When a dictation that needed it last ended.
    last_used: Option<Instant>,
    /// What it was last made ready for in this dictation, or why it cannot
    /// do it. It tries once: the next dictation tries again.
    readied: Option<(CleanupModel, Task, Result<(), String>)>,
}

impl DeviceWriter {
    /// Loads `model` and has it read its instructions for `task`.
    pub(super) fn ready(
        &mut self,
        models: &dyn Models,
        model: CleanupModel,
        task: &Task,
    ) -> Result<(), String> {
        if let Some((readied, its_task, outcome)) = &self.readied
            && (*readied, its_task) == (model, task)
        {
            return outcome.clone();
        }
        let outcome = self.load(models, model, task);
        self.readied = Some((model, task.clone(), outcome.clone()));
        outcome
    }

    fn load(
        &mut self,
        models: &dyn Models,
        model: CleanupModel,
        task: &Task,
    ) -> Result<(), String> {
        if matches!(task, Task::Follow(_)) && !model.follows_instructions() {
            return Err(format!("{model} can only tidy"));
        }
        if !self.has(model) {
            // Another model goes first, to spare memory.
            self.loaded = None;
            if !models.missing(model.into()).is_empty() {
                return Err(format!("{model} is not downloaded"));
            }
            let started = Instant::now();
            let cleaner = models.cleaner(model).map_err(|e| e.to_string())?;
            log::info!(
                "dictation: {model} loaded in {:.1} s",
                started.elapsed().as_secs_f64()
            );
            self.loaded = Some((model, cleaner));
        }
        if let Some((_, cleaner)) = &mut self.loaded
            && let Err(error) = cleaner.prepare(task)
        {
            // Writing prepares it again, and says what is wrong if it must.
            log::warn!("dictation: {model} could not get ready: {error}");
        }
        Ok(())
    }

    /// `heard` with `task` done by the model made ready, which stops between
    /// words once `stop` says so.
    pub(super) fn write(
        &mut self,
        heard: &str,
        task: &Task,
        stop: &mut dyn FnMut() -> bool,
    ) -> Result<String, String> {
        let (_, cleaner) = self
            .loaded
            .as_mut()
            .ok_or("the cleanup model is not loaded")?;
        cleaner
            .clean(heard, task, stop)
            .map_err(|error| error.to_string())
    }

    pub(super) fn has(&self, model: CleanupModel) -> bool {
        self.loaded.as_ref().is_some_and(|(m, _)| *m == model)
    }

    /// A dictation ended. The model's idle time starts now if the dictation
    /// needed it, and otherwise runs on.
    pub(super) fn rest(&mut self, now: Instant) {
        if self.readied.take().is_some() {
            self.last_used = Some(now);
        }
    }

    /// How long until the model has been idle for `limit`, if one is loaded.
    pub(super) fn idle_left(&self, limit: Duration, now: Instant) -> Option<Duration> {
        self.loaded.as_ref()?;
        Some(limit.saturating_sub(now.saturating_duration_since(self.last_used?)))
    }

    pub(super) fn unload(&mut self) {
        *self = Self::default();
    }
}

/// `heard` with `task` done by `provider`, on a thread of its own, so that
/// `interrupted` is asked often while it answers. An error there gives up.
pub(super) fn write_elsewhere<E>(
    provider: &Provider,
    thinking: Option<Thinking>,
    task: &Task,
    heard: &str,
    mut interrupted: impl FnMut() -> Result<(), E>,
) -> Result<Result<String, String>, E> {
    let stop = Arc::new(AtomicBool::new(false));
    let (done, answer) = mpsc::channel();
    let given_up = stop.clone();
    let (provider, task, heard) = (provider.clone(), task.clone(), heard.to_owned());
    let spawned = thread::Builder::new()
        .name("dictation-write".into())
        .spawn(move || {
            let written = cleanup::provider::write(&provider, thinking, &task, &heard, &given_up);
            let _ = done.send(written.map_err(|error| error.to_string()));
        });
    if let Err(error) = spawned {
        return Ok(Err(format!("could not start a thread: {error}")));
    }
    loop {
        if let Err(end) = interrupted() {
            stop.store(true, Ordering::Relaxed);
            return Err(end);
        }
        match answer.recv_timeout(POLL) {
            Ok(written) => return Ok(written),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Ok(Err("the request stopped unexpectedly".into()));
            }
        }
    }
}
