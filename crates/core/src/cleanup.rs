//! Dictation cleanup: a local language model tidies what was said before it
//! is pasted. It removes filler words and fixes punctuation, without changing
//! what was said. Nothing leaves the device.
//!
//! The model is S1-mini by Superwhisper ([`crate::models::CLEANUP`]). It was
//! trained on one input format: [`SYSTEM_PROMPT`], then a user message of a
//! control line and the dictation. The control line picks a [`Style`] from
//! fixed values; others, or other wording, can make it garble the text, so
//! both are types here rather than free text.
//!
//! [`llama`] runs it through llama.cpp, behind the `cleanup` feature, which
//! compiles llama.cpp from C++ source. Without the feature, loading a
//! [`Cleaner`] fails and dictation pastes its text as it was heard.

#[cfg(feature = "cleanup")]
pub mod llama;

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::BoxError;

/// S1-mini's system prompt, word for word as it was trained.
pub const SYSTEM_PROMPT: &str = "You are a text normalizer for speech-to-text transcripts. The input begins with a control line specifying the styling, structure, and context settings; clean the transcript to match those settings and output only the cleaned text.";

/// Declares a style axis: its values, their names in the control line, and
/// parsing from those names.
macro_rules! axis {
    ($(#[$doc:meta])* $name:ident { $($(#[$vdoc:meta])* $variant:ident = $value:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub enum $name {
            $($(#[$vdoc])* $variant),+
        }

        impl $name {
            pub const ALL: &[Self] = &[$(Self::$variant),+];

            /// Its name in the control line, settings and on the command line.
            pub fn value(self) -> &'static str {
                match self {
                    $(Self::$variant => $value),+
                }
            }
        }

        impl FromStr for $name {
            type Err = String;

            fn from_str(value: &str) -> Result<Self, String> {
                Self::ALL
                    .iter()
                    .copied()
                    .find(|axis| axis.value() == value)
                    .ok_or_else(|| {
                        let values: Vec<&str> = Self::ALL.iter().map(|axis| axis.value()).collect();
                        format!("unknown {} {value:?}; try one of {}", stringify!($name).to_lowercase(), values.join(", "))
                    })
            }
        }
    };
}

axis! {
    /// The register: how much of the speaker's voice survives.
    Styling {
        /// Lowercase, without apostrophes, colloquialisms kept.
        Casual = "casual",
        /// The speaker's phrasing, with "I" capitalised.
        SemiCasual = "semi-casual",
        /// Standard written English, contractions kept.
        SemiFormal = "semi-formal",
        /// Contractions expanded too.
        Formal = "formal",
    }
}

axis! {
    /// Whether three or more items may become a bulleted list.
    Structure {
        Prose = "prose",
        Lists = "lists",
    }
}

axis! {
    /// Where the text goes.
    Context {
        General = "general",
        /// Lays out a greeting line and a sign-off.
        Email = "email",
    }
}

/// How S1-mini tidies a dictation. The default is semi-formal, with lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    pub styling: Styling,
    pub structure: Structure,
    pub context: Context,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            styling: Styling::SemiFormal,
            structure: Structure::Lists,
            context: Context::General,
        }
    }
}

impl Style {
    /// The user message: the control line, then the dictation.
    pub fn message(&self, text: &str) -> String {
        format!("{self}\n{text}")
    }
}

impl fmt::Display for Style {
    /// The control line, such as
    /// `[Styling: semi-formal] [Structure: lists] [Context: general]`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "[Styling: {}] [Structure: {}] [Context: {}]",
            self.styling.value(),
            self.structure.value(),
            self.context.value()
        )
    }
}

/// A loaded cleanup model.
pub trait Cleaner: Send {
    /// `text` tidied in `style`. Empty when the dictation was only filler,
    /// such as "um".
    fn clean(&mut self, text: &str, style: Style) -> Result<String, BoxError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_message_starts_with_the_trained_control_line() {
        let style = Style {
            styling: Styling::SemiCasual,
            context: Context::Email,
            ..Style::default()
        };
        assert_eq!(
            style.message("so um hi"),
            "[Styling: semi-casual] [Structure: lists] [Context: email]\nso um hi"
        );
        assert_eq!("formal".parse(), Ok(Styling::Formal));
        assert!("paragraphs".parse::<Structure>().is_err());
    }
}
