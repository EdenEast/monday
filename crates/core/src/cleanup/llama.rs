//! S1-mini through llama.cpp, with the `llama-cpp-2` crate. CPU only for
//! now; about 0.6 s to load and 0.5 s per dictation.

use std::fmt;
use std::num::NonZeroU32;
use std::path::Path;

use llama_cpp_2::context::params::LlamaContextParams;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::model::{LlamaChatMessage, LlamaModel};
use llama_cpp_2::sampling::LlamaSampler;

use super::{Cleaner, SYSTEM_PROMPT, Style};
use crate::BoxError;

/// Room for the prompt and the reply. Dictations are short.
const CONTEXT_TOKENS: u32 = 4096;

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

/// A GGUF chat model, loaded.
///
/// llama.cpp allows one backend at a time in a process, so only one `Llama`
/// may be loaded at once. Dictation keeps at most one.
pub struct Llama {
    // Field order matters: the model must drop before the backend.
    model: LlamaModel,
    backend: LlamaBackend,
}

impl Llama {
    pub fn load(path: &Path) -> Result<Self, CleanupError> {
        let mut backend = LlamaBackend::init().map_err(fail)?;
        backend.void_logs();
        let model = LlamaModel::load_from_file(&backend, path, &LlamaModelParams::default())
            .map_err(fail)?;
        Ok(Self { model, backend })
    }

    /// The cleaned text. Greedy decoding, so the same input gives the same output.
    pub fn clean(&self, text: &str, style: Style) -> Result<String, CleanupError> {
        let prompt = self.prompt(&style.message(text))?;
        let vocab = self.model.vocab();
        let tokens = vocab.tokenize(prompt.as_bytes(), false, true);
        let context_params = LlamaContextParams::default()
            .with_n_ctx(NonZeroU32::new(CONTEXT_TOKENS))
            .with_n_batch(CONTEXT_TOKENS);
        let mut context = self
            .model
            .new_context(&self.backend, context_params)
            .map_err(fail)?;

        let prompt_len = i32::try_from(tokens.len()).map_err(fail)?;
        // The reply should be about as long as the input; allow plenty more.
        let max_reply = prompt_len.saturating_mul(2).saturating_add(64);
        if prompt_len.saturating_add(max_reply) > i32::try_from(CONTEXT_TOKENS).map_err(fail)? {
            return Err(CleanupError("the dictation is too long".into()));
        }

        let mut batch = LlamaBatch::new(CONTEXT_TOKENS as usize, 1);
        for (pos, &token) in (0..).zip(&tokens) {
            batch
                .add(token, pos, &[0], pos == prompt_len - 1)
                .map_err(fail)?;
        }
        context.decode(&mut batch).map_err(fail)?;

        let mut sampler = LlamaSampler::greedy();
        let mut reply = Vec::new();
        let mut pos = prompt_len;
        let mut finished = false;
        while pos < prompt_len + max_reply {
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
        // A reply cut off at the limit is partial or looping; the caller
        // keeps the dictation as heard instead.
        if !finished {
            return Err(CleanupError("the reply did not finish".into()));
        }
        let reply = String::from_utf8_lossy(&reply);
        // Thinking models may still think; keep only the answer.
        let answer = reply
            .rsplit_once("</think>")
            .map_or(&*reply, |(_, after)| after);
        Ok(answer.trim().to_owned())
    }

    /// The chat prompt, in the template stored in the model file.
    fn prompt(&self, message: &str) -> Result<String, CleanupError> {
        let template = self.model.chat_template(None).map_err(fail)?;
        let thinks = template.as_c_str().to_string_lossy().contains("<think>");
        let chat = [
            LlamaChatMessage::new("system".into(), SYSTEM_PROMPT.into()).map_err(fail)?,
            LlamaChatMessage::new("user".into(), message.to_owned()).map_err(fail)?,
        ];
        let mut prompt = self
            .model
            .apply_chat_template(&template, &chat, true)
            .map_err(fail)?;
        // Qwen3-style models think first unless given an empty thought.
        // Cleanup needs no thinking, and it would slow every dictation.
        if thinks {
            prompt.push_str("<think>\n\n</think>\n\n");
        }
        Ok(prompt)
    }
}

impl Cleaner for Llama {
    fn clean(&mut self, text: &str, style: Style) -> Result<String, BoxError> {
        Ok(Llama::clean(self, text, style)?)
    }
}
