//! The cleanup models through llama.cpp, with the `llama-cpp-2` crate. CPU
//! only for now. S1-mini takes about 0.4 s to load and 0.2 s per dictation.

use std::fmt;
use std::num::NonZeroU32;
use std::path::Path;
use std::sync::OnceLock;

use llama_cpp_2::LogOptions;
use llama_cpp_2::context::LlamaContext;
use llama_cpp_2::context::params::{KvCacheType, LlamaContextParams};
use llama_cpp_2::context::session::{LlamaStateSeqFlags, SeqState};
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::model::{LlamaChatMessage, LlamaModel};
use llama_cpp_2::sampling::LlamaSampler;
use llama_cpp_2::token::LlamaToken;

use super::{Cleaner, Prompt, Task};
use crate::BoxError;
use crate::memory::{self, Tracked};
use crate::models::{CleanupModel, CleanupPrompt};

/// Maximum room for the prompt and the reply. Dictations are short, so each
/// call sizes its context to what it actually needs up to this ceiling.
const MAX_CONTEXT_TOKENS: u32 = 4096;
/// Minimum context size (rounded to a multiple of 64).
const MIN_CONTEXT_TOKENS: u32 = 256;
/// Cap on the micro-batch size so long dictations keep the compute buffer small.
const MAX_UBATCH_TOKENS: u32 = 512;

/// Context size in tokens for a prompt and its reply budget, or `None` if it
/// exceeds [`MAX_CONTEXT_TOKENS`].
fn context_tokens_for(prompt_len: i32, max_reply: i32) -> Option<u32> {
    let needed = u32::try_from(prompt_len.checked_add(max_reply)?).ok()?;
    if needed > MAX_CONTEXT_TOKENS {
        return None;
    }
    let rounded = needed.max(MIN_CONTEXT_TOKENS).next_multiple_of(64);
    Some(rounded.min(MAX_CONTEXT_TOKENS))
}

#[derive(Debug)]
pub struct CleanupError(String);

impl fmt::Display for CleanupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cleanup failed: {}", self.0)
    }
}

impl std::error::Error for CleanupError {}

fn fail(error: impl fmt::Display) -> CleanupError {
    CleanupError(error.to_string())
}

struct Loaded {
    // Field order matters: the model must drop before the backend.
    model: LlamaModel,
    backend: LlamaBackend,
}

/// A GGUF chat model, loaded.
///
/// llama.cpp allows one backend at a time in a process, so only one `Llama`
/// may be loaded at once. Dictation keeps at most one.
pub struct Llama {
    loaded: Tracked<Loaded>,
    format: CleanupPrompt,
    ready: Option<Ready>,
}

/// The part of the prompt before the dictation, already read. It is the same
/// for every dictation in one style. For a general model it is hundreds of
/// tokens, which take several times longer to read than the dictation.
struct Ready {
    tokens: Vec<LlamaToken>,
    state: SeqState,
}

struct LogMessage {
    module: Option<String>,
    message: Option<String>,
}

impl tracing_core::field::Visit for LogMessage {
    fn record_str(&mut self, field: &tracing_core::Field, value: &str) {
        match field.name() {
            "module" => self.module = Some(value.to_owned()),
            "message" => self.message = Some(value.to_owned()),
            _ => {}
        }
    }

    fn record_debug(&mut self, field: &tracing_core::Field, value: &dyn fmt::Debug) {
        match field.name() {
            "module" if self.module.is_none() => self.module = Some(format!("{value:?}")),
            "message" if self.message.is_none() => self.message = Some(format!("{value:?}")),
            _ => {}
        }
    }
}

fn map_level(level: tracing_core::Level) -> log::Level {
    match level {
        tracing_core::Level::ERROR => log::Level::Error,
        tracing_core::Level::WARN => log::Level::Warn,
        _ => log::Level::Debug,
    }
}

/// Bridges `llama-cpp-2`'s tracing events into Monday's `log` backend:
/// warnings and errors stay at their level so failures remain visible, while
/// info/debug lines (including buffer sizes) log at `debug` level.
struct LlamaLogBridge;

impl tracing_core::Subscriber for LlamaLogBridge {
    fn enabled(&self, metadata: &tracing_core::Metadata<'_>) -> bool {
        metadata.target() == "llama-cpp-2"
            && log::log_enabled!(
                target: "monday_core::cleanup::llama",
                map_level(*metadata.level())
            )
    }

    fn new_span(&self, _span: &tracing_core::span::Attributes<'_>) -> tracing_core::span::Id {
        tracing_core::span::Id::from_u64(1)
    }

    fn record(&self, _span: &tracing_core::span::Id, _values: &tracing_core::span::Record<'_>) {}

    fn record_follows_from(
        &self,
        _span: &tracing_core::span::Id,
        _follows: &tracing_core::span::Id,
    ) {
    }

    fn event(&self, event: &tracing_core::Event<'_>) {
        if !self.enabled(event.metadata()) {
            return;
        }
        let mut visitor = LogMessage {
            module: None,
            message: None,
        };
        event.record(&mut visitor);
        if let Some(message) = visitor.message {
            let trimmed = message.trim();
            if !trimmed.is_empty() {
                let level = map_level(*event.metadata().level());
                match visitor.module.as_deref() {
                    Some(module) => {
                        log::log!(target: "monday_core::cleanup::llama", level, "{module}: {trimmed}");
                    }
                    None => {
                        log::log!(target: "monday_core::cleanup::llama", level, "{trimmed}");
                    }
                }
            }
        }
    }

    fn enter(&self, _span: &tracing_core::span::Id) {}
    fn exit(&self, _span: &tracing_core::span::Id) {}
}

fn install_llama_logging() {
    static INSTALLED: OnceLock<()> = OnceLock::new();
    INSTALLED.get_or_init(|| {
        let _ = tracing_core::dispatcher::set_global_default(tracing_core::Dispatch::new(
            LlamaLogBridge,
        ));
        llama_cpp_2::send_logs_to_tracing(LogOptions::default().with_logs_enabled(true));
    });
}

impl Llama {
    /// Loads `model` from the models folder.
    pub fn load(models_dir: &Path, model: CleanupModel) -> Result<Self, CleanupError> {
        let spec = model.spec();
        let path = spec.file.local_path(models_dir);
        install_llama_logging();
        let loaded = Tracked::load("cleanup model load", "cleanup model unload", || {
            let backend = LlamaBackend::init().map_err(fail)?;
            let model = LlamaModel::load_from_file(&backend, &path, &LlamaModelParams::default())
                .map_err(fail)?;
            Ok(Loaded { model, backend })
        })?;
        Ok(Self {
            loaded,
            format: spec.prompt,
            ready: None,
        })
    }

    /// Reads the part of the prompt before the dictation, unless it is
    /// `ready` from an earlier one, and returns the tokens of the rest.
    fn prepare(&mut self, text: &str, task: &Task) -> Result<Vec<LlamaToken>, CleanupError> {
        let prompt = super::prompt(self.format, task, text)
            .ok_or_else(|| CleanupError("this model cannot follow instructions".into()))?;
        let (fixed, rest) = self.prompt(prompt)?;
        let vocab = self.loaded.model.vocab();
        let tokens = vocab.tokenize(fixed.as_bytes(), false, true);
        let rest = vocab.tokenize(rest.as_bytes(), false, true);
        if self
            .ready
            .as_ref()
            .is_none_or(|ready| ready.tokens != tokens)
        {
            self.ready = None;
            let len = i32::try_from(tokens.len()).map_err(fail)?;
            let mut context = self.context(len, 0, tokens.len())?;
            read(&mut context, &tokens, 0)?;
            let state = context
                .state_seq_get(0, LlamaStateSeqFlags::empty())
                .map_err(fail)?;
            drop(context);
            self.ready = Some(Ready { tokens, state });
        }
        Ok(rest)
    }

    /// A context with room for `prompt_len` tokens and a reply, which reads
    /// up to `batch` tokens at once.
    fn context(
        &self,
        prompt_len: i32,
        max_reply: i32,
        batch: usize,
    ) -> Result<LlamaContext<'_>, CleanupError> {
        let Some(n_ctx) = context_tokens_for(prompt_len, max_reply) else {
            return Err(CleanupError("the dictation is too long".into()));
        };
        let batch = u32::try_from(batch.max(1)).map_err(fail)?;
        let params = LlamaContextParams::default()
            .with_n_ctx(NonZeroU32::new(n_ctx))
            .with_n_batch(batch)
            .with_n_ubatch(batch.min(MAX_UBATCH_TOKENS))
            .with_n_seq_max(1)
            .with_n_threads(crate::ggml_threads())
            .with_n_threads_batch(crate::ggml_threads())
            .with_type_k(KvCacheType::Q8_0)
            .with_type_v(KvCacheType::Q8_0);
        self.loaded
            .model
            .new_context(&self.loaded.backend, params)
            .map_err(fail)
    }

    /// The cleaned text. Greedy decoding, so the same input gives the same output.
    pub fn clean(
        &mut self,
        text: &str,
        task: &Task,
        stop: &mut dyn FnMut() -> bool,
    ) -> Result<String, CleanupError> {
        let before = memory::snapshot_if(log::Level::Info);
        let rest = self.prepare(text, task)?;
        let Some(ready) = &self.ready else {
            return Err(CleanupError("the instructions were not read".into()));
        };
        let vocab = self.loaded.model.vocab();
        let fixed_len = i32::try_from(ready.tokens.len()).map_err(fail)?;
        let rest_len = i32::try_from(rest.len()).map_err(fail)?;
        let prompt_len = fixed_len.saturating_add(rest_len);
        // A tidied reply is about as long as the input; allow plenty more.
        // Instructions may ask for a greeting, a heading or a list besides.
        let extra = match task {
            Task::Tidy(_) => 64,
            Task::Follow(_) => 256,
        };
        let max_reply = rest_len.saturating_mul(2).saturating_add(extra);
        let mut context = self.context(prompt_len, max_reply, rest.len())?;
        memory::log_delta(log::Level::Debug, "cleanup context allocated", before);
        context.state_seq_set(&ready.state, 0).map_err(fail)?;
        let mut batch = read(&mut context, &rest, fixed_len)?;

        let mut sampler = LlamaSampler::greedy();
        let mut reply = Vec::new();
        let mut pos = prompt_len;
        let mut finished = false;
        while pos < prompt_len + max_reply {
            if stop() {
                return Err(CleanupError("it was stopped".into()));
            }
            let token = sampler.sample(&context, batch.n_tokens() - 1);
            if vocab.is_eog(token) {
                finished = true;
                break;
            }
            reply.extend(vocab.token_to_piece(token, false, None));
            batch.clear();
            batch.add(token, pos, &[0], true).map_err(fail)?;
            context.decode(&mut batch).map_err(fail)?;
            pos += 1;
        }
        drop(batch);
        drop(context);
        memory::reclaim();
        // A reply cut off at the limit is partial or looping; the caller
        // keeps the dictation as heard instead.
        if !finished {
            memory::log_delta(log::Level::Info, "cleanup cut off", before);
            return Err(CleanupError("the reply did not finish".into()));
        }
        let reply = String::from_utf8_lossy(&reply);
        // Thinking models may still think; keep only the answer.
        let answer = reply
            .rsplit_once("</think>")
            .map_or(&*reply, |(_, after)| after);
        memory::log_delta(log::Level::Info, "cleanup done", before);
        Ok(answer.trim().to_owned())
    }

    /// The prompt: the part before the dictation, which stays the same, and
    /// the rest. A chat is put in the template stored in the model file.
    fn prompt(&self, asked: Prompt) -> Result<(String, String), CleanupError> {
        let (system, examples, user) = match asked {
            Prompt::Chat {
                system,
                examples,
                user,
            } => (system, examples, user),
            Prompt::Plain { fixed, rest } => return Ok((fixed, rest)),
        };
        let model = &self.loaded.model;
        let template = model.chat_template(None).map_err(fail)?;
        let thinks = template.as_c_str().to_string_lossy().contains("<think>");
        let mut turns = vec![("system", system)];
        for (message, reply) in examples {
            turns.extend([("user", message), ("assistant", reply)]);
        }
        turns.push(("user", user.clone()));
        let chat = turns
            .into_iter()
            .map(|(role, text)| LlamaChatMessage::new(role.into(), text))
            .collect::<Result<Vec<_>, _>>()
            .map_err(fail)?;
        let mut prompt = model
            .apply_chat_template(&template, &chat, true)
            .map_err(fail)?;
        // Qwen3-style models think first unless given an empty thought.
        // Cleanup needs no thinking, and it would slow every dictation.
        if thinks {
            prompt.push_str("<think>\n\n</think>\n\n");
        }
        let Some(at) = prompt.rfind(&user) else {
            return Err(CleanupError("the chat template changed the text".into()));
        };
        let rest = prompt.split_off(at);
        Ok((prompt, rest))
    }
}

/// Reads `tokens` into `context` from position `start`. The batch returned
/// ends with the last of them, to sample the reply from.
fn read(
    context: &mut LlamaContext<'_>,
    tokens: &[LlamaToken],
    start: i32,
) -> Result<LlamaBatch<'static>, CleanupError> {
    let mut batch = LlamaBatch::new(tokens.len().max(1), 1);
    for (n, (pos, &token)) in (start..).zip(tokens).enumerate() {
        batch
            .add(token, pos, &[0], n + 1 == tokens.len())
            .map_err(fail)?;
    }
    context.decode(&mut batch).map_err(fail)?;
    Ok(batch)
}

impl Cleaner for Llama {
    fn prepare(&mut self, task: &Task) -> Result<(), BoxError> {
        Llama::prepare(self, "", task)?;
        Ok(())
    }

    fn clean(
        &mut self,
        text: &str,
        task: &Task,
        stop: &mut dyn FnMut() -> bool,
    ) -> Result<String, BoxError> {
        let reply = Llama::clean(self, text, task, stop)?;
        super::checked(task, text, reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_size_scales_with_prompt_and_respects_bounds() {
        assert_eq!(context_tokens_for(10, 84), Some(MIN_CONTEXT_TOKENS));
        assert_eq!(context_tokens_for(100, 264), Some(384));
        assert_eq!(context_tokens_for(1000, 2064), Some(3072));
        assert_eq!(context_tokens_for(1344, 2752), Some(MAX_CONTEXT_TOKENS));
        assert_eq!(context_tokens_for(1400, 2864), None);
    }
}
