//! How one dictation becomes text: which model hears it, and what is done
//! with the words. The app's modes, with their names and apps, end up as
//! one of these; the engine knows nothing else about them.

use crate::cleanup::Task;
use crate::models::{CleanupModel, Pack, SpeechModel};
use crate::notes::{Provider, Thinking};

/// How one dictation becomes text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipe {
    /// Hears the words. During a meeting the meeting's own model does,
    /// since two would compete for the processor.
    pub speech: SpeechModel,
    /// `None` keeps the words as they were heard.
    pub writing: Option<Writing>,
}

/// What is done with the words, and by whom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Writing {
    pub task: Task,
    pub writer: Writer,
}

impl Writing {
    /// Whether deleting `pack` would break it.
    pub(super) fn needs(&self, pack: Pack) -> bool {
        matches!(self.writer, Writer::Device(model) if pack == Pack::Cleanup(model))
    }
}

/// The language model that writes a dictation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Writer {
    /// A downloaded model, run by Monday.
    Device(CleanupModel),
    Provider {
        provider: Provider,
        thinking: Option<Thinking>,
    },
}

impl Recipe {
    /// The words as they were heard.
    pub fn exact(speech: SpeechModel) -> Self {
        Self {
            speech,
            writing: None,
        }
    }
}
