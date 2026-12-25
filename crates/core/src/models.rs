//! Model files (D9): a manifest compiled into the app, and a downloader.
//!
//! The speech model is a choice ([`SpeechModel`]); diarization and voice
//! detection ([`SHARED`]) are the same whichever speech model runs. The
//! dictation cleanup models ([`CleanupModel`]) are optional. A [`Pack`] is
//! what downloads and deletes as one.
//!
//! Adding a model is one entry in a table here: [`SpeechModel::spec`] or
//! [`CleanupModel::spec`].
//!
//! Every file is pinned by URL, size and SHA-256. Downloading is the only
//! network call Monday makes, and it sends no user data.
//!
//! A download writes `<file>.part`, resuming it with an HTTP range request
//! when a previous attempt was cut off. The part is renamed to its final
//! name only after its size and checksum match, so a file under its final
//! name is always a verified one. Retrying after any failure is safe.

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// One model file to download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelFile {
    /// Path under the models folder, with `/` separators.
    pub path: &'static str,
    pub size: u64,
    /// Lower-case hex.
    pub sha256: &'static str,
    pub url: &'static str,
    /// Licence and credit, shown in the app (CC-BY needs attribution).
    pub credit: &'static str,
}

/// Parakeet TDT 0.6B v3, Ultra fine-tune, `Q8_0` GGUF (D8).
const ULTRA: ModelFile = ModelFile {
    path: "speech/parakeet-ultra/parakeet-ultra-Q8_0.gguf",
    size: 740_363_168,
    sha256: "007a59761e9258779f189df396b50d12b83bb5b79e66df4b955c230d2f2a0a59",
    url: "https://huggingface.co/handy-computer/parakeet-ultra-gguf/resolve/a1539be1b849ea7463b88343e5277b373d0c4ea9/parakeet-ultra-Q8_0.gguf",
    credit: "Parakeet TDT 0.6B v3 by NVIDIA, Ultra fine-tune by Moondream, GGUF by transcribe.cpp (CC-BY-4.0)",
};

/// NVIDIA's Parakeet TDT 0.6B v3, `Q8_0` GGUF.
const V3: ModelFile = ModelFile {
    path: "speech/parakeet-v3/parakeet-tdt-0.6b-v3-Q8_0.gguf",
    size: 739_508_576,
    sha256: "5859f77944efcd8eafa23a6350731960b2b55b2203df51f319665c807d802cc7",
    url: "https://huggingface.co/handy-computer/parakeet-tdt-0.6b-v3-gguf/resolve/d8d8c32cb2017c57e5307767343e97870f8a7f53/parakeet-tdt-0.6b-v3-Q8_0.gguf",
    credit: "Parakeet TDT 0.6B v3 by NVIDIA, GGUF by transcribe.cpp (CC-BY-4.0)",
};

/// NVIDIA's English-only Parakeet TDT 0.6B v2, `Q8_0` GGUF.
const V2: ModelFile = ModelFile {
    path: "speech/parakeet-v2/parakeet-tdt-0.6b-v2-Q8_0.gguf",
    size: 729_574_912,
    sha256: "f0d0e99cebb6d3b83f1f7069b82b5d3c2e39a54545b0da039cb4bafd9c4e5caa",
    url: "https://huggingface.co/handy-computer/parakeet-tdt-0.6b-v2-gguf/resolve/58239cf6d0ecb0af921e7936c1e5e0a8dba91dbb/parakeet-tdt-0.6b-v2-Q8_0.gguf",
    credit: "Parakeet TDT 0.6B v2 by NVIDIA, GGUF by transcribe.cpp (CC-BY-4.0)",
};

/// Orukeet, a community fine-tune of Parakeet v3, `Q8_0` GGUF.
const ORUKEET: ModelFile = ModelFile {
    path: "speech/orukeet/orukeet-Q8_0.gguf",
    size: 739_508_704,
    sha256: "68cd64b2a6c3c747f0a9f109884ed75b277c266c0fb8e5888c5a9f4d824fb9f7",
    url: "https://huggingface.co/handy-computer/orukeet-gguf/resolve/c5511a3850fce1cbbfa5d94ef815966e1d99275f/orukeet-Q8_0.gguf",
    credit: "Orukeet by Oruk, from Parakeet TDT 0.6B v3 by NVIDIA, GGUF by transcribe.cpp (CC-BY-SA-4.0)",
};

// The transcribe.cpp models. Each is one GGUF file, converted and checked
// against the original's word error rate by the transcribe.cpp project.

const COHERE_V2: ModelFile = ModelFile {
    path: "speech/cohere-v2/cohere-transcribe-2.0-Q4_K_M.gguf",
    size: 1_404_711_296,
    sha256: "27ce7f9d9a69bf00353e8d69a17a4a79f070fad993a3e836ab76514589da8890",
    url: "https://huggingface.co/handy-computer/cohere-transcribe-2.0-gguf/resolve/c5ee570b152bafdede71a08da15a10526d889209/cohere-transcribe-2.0-Q4_K_M.gguf",
    credit: "Cohere Transcribe 2 by Cohere Labs, GGUF by transcribe.cpp (Apache-2.0)",
};

const COHERE_V2_NANO: ModelFile = ModelFile {
    path: "speech/cohere-v2-nano/cohere-transcribe-2.0-nano-Q4_K_M.gguf",
    size: 334_728_224,
    sha256: "96685bb54510d43e6cd7c729d02931a232466721cc4de3cec5d5d4f3438bcf81",
    url: "https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf/resolve/e964315c3683c5c767418452ccce0819f455ac11/cohere-transcribe-2.0-nano-Q4_K_M.gguf",
    credit: "Cohere Transcribe 2 Nano by Cohere Labs, GGUF by transcribe.cpp (Apache-2.0)",
};

const WHISPER_LARGE_V3: ModelFile = ModelFile {
    path: "speech/whisper-large-v3/whisper-large-v3-Q8_0.gguf",
    size: 1_668_741_440,
    sha256: "2fa1a5f179f8a511a53e2108db270aa4af3ce08cd976af4180e2854666bb4ba3",
    url: "https://huggingface.co/handy-computer/whisper-large-v3-gguf/resolve/274ad1d1cf680b7ee53cc70f78461394cd3a344b/whisper-large-v3-Q8_0.gguf",
    credit: "Whisper Large v3 by OpenAI, GGUF by transcribe.cpp (Apache-2.0)",
};

const WHISPER_LARGE_V3_TURBO: ModelFile = ModelFile {
    path: "speech/whisper-large-v3-turbo/whisper-large-v3-turbo-Q8_0.gguf",
    size: 886_381_728,
    sha256: "257aa7ec9121c22c167d5e2c49e3e76b4ba0e6e27ebc13074eba0a80f8190220",
    url: "https://huggingface.co/handy-computer/whisper-large-v3-turbo-gguf/resolve/18ada752005f5fddef499256f9a458d0b37a203a/whisper-large-v3-turbo-Q8_0.gguf",
    credit: "Whisper Large v3 Turbo by OpenAI, GGUF by transcribe.cpp (MIT)",
};

const WHISPER_SMALL: ModelFile = ModelFile {
    path: "speech/whisper-small/whisper-small-Q8_0.gguf",
    size: 269_751_136,
    sha256: "9b9c8811bbcc82a7766f0fb0925614bdacb0923b2cc630daeac17108b655b860",
    url: "https://huggingface.co/handy-computer/whisper-small-gguf/resolve/4afdc7942ecf1997f359deae48a63506b062eac4/whisper-small-Q8_0.gguf",
    credit: "Whisper Small by OpenAI, GGUF by transcribe.cpp (Apache-2.0)",
};

const WHISPER_BASE: ModelFile = ModelFile {
    path: "speech/whisper-base/whisper-base-Q8_0.gguf",
    size: 84_962_880,
    sha256: "81c069428bc8a24551a8169cf31cf09bcfd9d4cf50389ae281323c9aa9648c81",
    url: "https://huggingface.co/handy-computer/whisper-base-gguf/resolve/42fcd2077de47c36d779309e0e91b76ec620f56d/whisper-base-Q8_0.gguf",
    credit: "Whisper Base by OpenAI, GGUF by transcribe.cpp (Apache-2.0)",
};

const PARAKEET_110M: ModelFile = ModelFile {
    path: "speech/parakeet-110m/parakeet-tdt_ctc-110m-Q8_0.gguf",
    size: 135_373_280,
    sha256: "7dd44c74a331d788a4e5f8b16913b3feb29ced22cf5613aad0e0f6cd30516296",
    url: "https://huggingface.co/handy-computer/parakeet-tdt_ctc-110m-gguf/resolve/1c3f0d5378fdd358905cc410a93ed9e64f52d170/parakeet-tdt_ctc-110m-Q8_0.gguf",
    credit: "Parakeet TDT-CTC 110M by NVIDIA, GGUF by transcribe.cpp (CC-BY-4.0)",
};

const MOONSHINE_BASE: ModelFile = ModelFile {
    path: "speech/moonshine-base/moonshine-base-Q8_0.gguf",
    size: 77_476_480,
    sha256: "7f0027dfd857d310b63a85ef57cadf183da712cc374f85a648f8bc18aaa2efc8",
    url: "https://huggingface.co/handy-computer/moonshine-base-gguf/resolve/124f8cf8d3c1c56ad0f6ebc44aaafc0622e62d97/moonshine-base-Q8_0.gguf",
    credit: "Moonshine Base by Useful Sensors, GGUF by transcribe.cpp (MIT)",
};

/// Everything Monday knows about a speech model.
#[derive(Debug, Clone, Copy)]
pub struct SpeechSpec {
    pub name: &'static str,
    pub languages: &'static str,
    /// One short sentence: what it is good for.
    pub brief: &'static str,
    /// A few words each, on what sets it apart, such as "Fast".
    pub tags: &'static [&'static str],
    /// One or two sentences on when to pick it.
    pub about: &'static str,
    /// In one folder of its own, which deleting the model removes.
    pub file: ModelFile,
}

/// A speech-to-text model Monday can download and run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SpeechModel {
    #[default]
    ParakeetUltra,
    ParakeetV3,
    ParakeetV2,
    Orukeet,
    CohereV2,
    CohereV2Nano,
    #[serde(rename = "parakeet-110m")]
    Parakeet110m,
    MoonshineBase,
    WhisperLargeV3Turbo,
    WhisperLargeV3,
    WhisperSmall,
    WhisperBase,
}

// The language lists that several speech models share.
const EUROPEAN: &str = "25 European languages";
const WHISPER: &str = "99 languages";
const COHERE: &str = "14 languages";

impl SpeechModel {
    /// Every model, in the order the app lists them.
    pub const ALL: [Self; 12] = [
        Self::ParakeetUltra,
        Self::ParakeetV3,
        Self::ParakeetV2,
        Self::Orukeet,
        Self::CohereV2,
        Self::CohereV2Nano,
        Self::Parakeet110m,
        Self::MoonshineBase,
        Self::WhisperLargeV3Turbo,
        Self::WhisperLargeV3,
        Self::WhisperSmall,
        Self::WhisperBase,
    ];

    /// The name in settings files and on the command line.
    pub fn id(self) -> &'static str {
        match self {
            Self::ParakeetUltra => "parakeet-ultra",
            Self::ParakeetV3 => "parakeet-v3",
            Self::ParakeetV2 => "parakeet-v2",
            Self::Orukeet => "orukeet",
            Self::CohereV2 => "cohere-v2",
            Self::CohereV2Nano => "cohere-v2-nano",
            Self::Parakeet110m => "parakeet-110m",
            Self::MoonshineBase => "moonshine-base",
            Self::WhisperLargeV3Turbo => "whisper-large-v3-turbo",
            Self::WhisperLargeV3 => "whisper-large-v3",
            Self::WhisperSmall => "whisper-small",
            Self::WhisperBase => "whisper-base",
        }
    }

    pub fn spec(self) -> SpeechSpec {
        match self {
            Self::ParakeetUltra => SpeechSpec {
                name: "Parakeet Ultra",
                languages: EUROPEAN,
                brief: "Works best with clear speech in meetings and dictation.",
                tags: &["Fast"],
                about: "Moondream's fine-tune of Parakeet v3. Fast and accurate for clear speech. Monday's default.",
                file: ULTRA,
            },
            Self::ParakeetV3 => SpeechSpec {
                name: "Parakeet TDT v3",
                languages: EUROPEAN,
                brief: "Try it if Ultra mishears a speaker.",
                tags: &[],
                about: "NVIDIA's original multilingual Parakeet. Worth trying if Ultra mishears someone.",
                file: V3,
            },
            Self::ParakeetV2 => SpeechSpec {
                name: "Parakeet TDT v2",
                languages: "English",
                brief: "Useful when newer models mishear English speech.",
                tags: &[],
                about: "English only. Some find it steadier than v3 on English speech.",
                file: V2,
            },
            Self::Orukeet => SpeechSpec {
                name: "Orukeet",
                languages: EUROPEAN,
                brief: "An alternative to Parakeet, trained on different speech.",
                tags: &[],
                about: "A community fine-tune of Parakeet v3, trained on different data. Same speed.",
                file: ORUKEET,
            },
            Self::CohereV2 => SpeechSpec {
                name: "Cohere Transcribe 2",
                languages: COHERE,
                brief: "Catches more detail, but takes longer to transcribe.",
                tags: &["High accuracy"],
                about: "The most accurate here, but a large download and slower. Nine European languages, Arabic, Chinese, Japanese, Korean and Vietnamese.",
                file: COHERE_V2,
            },
            Self::CohereV2Nano => SpeechSpec {
                name: "Cohere Transcribe 2 Nano",
                languages: COHERE,
                brief: "The languages of Cohere Transcribe 2 in a smaller file.",
                tags: &["Compact", "Fast"],
                about: "Half the size of Parakeet and about as fast. The same languages as Cohere Transcribe 2.",
                file: COHERE_V2_NANO,
            },
            Self::Parakeet110m => SpeechSpec {
                name: "Parakeet 110M",
                languages: "English",
                brief: "Trades some accuracy for speed on English speech.",
                tags: &["Fastest", "Compact"],
                about: "A compact English model, and the fastest here. Makes more mistakes than the larger Parakeets.",
                file: PARAKEET_110M,
            },
            Self::MoonshineBase => SpeechSpec {
                name: "Moonshine Base",
                languages: "English",
                brief: "Transcribes English on older computers.",
                tags: &["Smallest download"],
                about: "The smallest download, for English on older computers. About as accurate as Parakeet 110M.",
                file: MOONSHINE_BASE,
            },
            Self::WhisperLargeV3Turbo => SpeechSpec {
                name: "Whisper Large v3 Turbo",
                languages: WHISPER,
                brief: "Knows more languages, but can be slow for live speech.",
                tags: &["For imports"],
                about: "Pick it to import recordings in a language the others do not know. Too slow for live use on most computers.",
                file: WHISPER_LARGE_V3_TURBO,
            },
            Self::WhisperLargeV3 => SpeechSpec {
                name: "Whisper Large v3",
                languages: WHISPER,
                brief: "Whisper’s most accurate model, for recorded audio.",
                tags: &["Imports only", "High accuracy"],
                about: "Whisper at its most accurate, and its slowest. For imports only.",
                file: WHISPER_LARGE_V3,
            },
            Self::WhisperSmall => SpeechSpec {
                name: "Whisper Small",
                languages: WHISPER,
                brief: "Transcribes English and other widely spoken languages.",
                tags: &["Compact"],
                about: "A small download for English and other widely spoken languages.",
                file: WHISPER_SMALL,
            },
            Self::WhisperBase => SpeechSpec {
                name: "Whisper Base",
                languages: WHISPER,
                brief: "Runs on older computers, with lower accuracy outside English.",
                tags: &["Compact"],
                about: "The smallest for languages other than English, for older computers. Makes many more mistakes outside English.",
                file: WHISPER_BASE,
            },
        }
    }

    pub fn name(self) -> &'static str {
        self.spec().name
    }

    pub fn file(self) -> ModelFile {
        self.spec().file
    }

    /// The folder its file is in, which is its own.
    pub fn dir(self, models: &Path) -> PathBuf {
        models.join("speech").join(self.id())
    }

    /// Bytes on disk once downloaded.
    pub fn size(self) -> u64 {
        self.file().size
    }
}

impl fmt::Display for SpeechModel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for SpeechModel {
    type Err = String;

    /// Parses an [`id`](Self::id).
    fn from_str(id: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|model| model.id() == id)
            .ok_or_else(|| {
                let ids = Self::ALL.map(Self::id);
                format!("unknown speech model {id:?}; try one of {}", ids.join(", "))
            })
    }
}

/// Moves Ultra out of `asr`, where Monday kept its only speech model before
/// there was a choice, into `speech/parakeet-ultra` beside the others. A
/// rename, so nothing downloads again. Does nothing once moved, or on a new
/// install. Call it before checking which models are installed.
pub fn move_old_folders(models: &Path) -> io::Result<()> {
    let old = models.join("asr");
    let new = SpeechModel::ParakeetUltra.dir(models);
    if !old.is_dir() || new.exists() {
        return Ok(());
    }
    if let Some(parent) = new.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::rename(&old, &new)?;
    log::info!("moved {} to {}", old.display(), new.display());
    Ok(())
}

/// Diarization: Streaming Sortformer v3 (Nemotron-3 Diarization), `Q8_0` GGUF.
pub const DIARIZER: ModelFile = ModelFile {
    path: "diar/Nemotron-3-Diarization-Q8_0.gguf",
    size: 108_664_384,
    sha256: "8bb6dbb3de10c94f2b413e83e0219f6a7c4a86e3a9be3074e2b46e17b9770028",
    url: "https://huggingface.co/handy-computer/Nemotron-3-Diarization-gguf/resolve/dfb4385f5adcd8a108821404b787dbf3835b4590/Nemotron-3-Diarization-Q8_0.gguf",
    credit: "Nemotron 3 Diarization (Streaming Sortformer) by NVIDIA, GGUF by transcribe.cpp (OpenMDW-1.1)",
};

/// Voice activity detection: Silero VAD v6.2, F32 GGUF.
pub const VAD: ModelFile = ModelFile {
    path: "vad/silero-vad-v6.2-F32.gguf",
    size: 1_241_056,
    sha256: "0d871a800c420fdd5d1b17a3aea4296d1c39608f0ff4a9295eb76457eb1c88e6",
    url: "https://huggingface.co/handy-computer/silero-vad-v6.2-gguf/resolve/a9b2d61c20ae4ddf3644edb34969e8185a485448/silero-vad-v6.2-F32.gguf",
    credit: "Silero VAD by Silero Team, GGUF by transcribe.cpp (MIT)",
};

/// Files every speech model needs alongside its own.
pub const SHARED: [ModelFile; 2] = [DIARIZER, VAD];

/// What a cleanup model expects to be asked; see [`crate::cleanup`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanupPrompt {
    /// S1-mini's trained control line.
    ControlLine,
    /// Instructions in plain words, for a general chat model.
    Instructions,
    /// Spokenly Cleanup 1's trained `key: value` lines.
    Fields,
}

/// Everything Monday knows about a cleanup model.
#[derive(Debug, Clone, Copy)]
pub struct CleanupSpec {
    pub name: &'static str,
    pub languages: &'static str,
    /// One short sentence: what it is good for.
    pub brief: &'static str,
    /// A few words each, on what sets it apart, such as "Fast".
    pub tags: &'static [&'static str],
    /// One or two sentences on when to pick it.
    pub about: &'static str,
    pub prompt: CleanupPrompt,
    pub file: ModelFile,
}

/// A language model that tidies dictations. llama.cpp runs them all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CleanupModel {
    #[default]
    S1Mini,
    Cleanup1,
    Qwen2b,
    Qwen4b,
}

impl CleanupModel {
    /// Every model, in the order the app lists them.
    pub const ALL: [Self; 4] = [Self::S1Mini, Self::Cleanup1, Self::Qwen2b, Self::Qwen4b];

    /// The name in settings files and on the command line.
    pub fn id(self) -> &'static str {
        match self {
            Self::S1Mini => "s1-mini",
            Self::Cleanup1 => "cleanup1",
            Self::Qwen2b => "qwen2b",
            Self::Qwen4b => "qwen4b",
        }
    }

    pub fn spec(self) -> CleanupSpec {
        match self {
            // Its licence asks that it is always called "S1-mini" by
            // "Superwhisper", with that capitalisation.
            Self::S1Mini => CleanupSpec {
                name: "S1-mini",
                languages: "English",
                brief: "Tidies English dictation.",
                tags: &["Fast"],
                about: "A small model by Superwhisper, made to tidy dictation. The fastest, and the best choice for English.",
                prompt: CleanupPrompt::ControlLine,
                file: ModelFile {
                    path: "cleanup/s1-mini-q4_k_m.gguf",
                    size: 484_219_808,
                    sha256: "3b41ebe2502cbd03e811d5d16b022f5ab551eda58d62597d152f89535003c634",
                    url: "https://huggingface.co/superwhisper/s1-mini-GGUF/resolve/34add00a48a2e5d24e5a4ee5405a99620a3a240c/s1-mini-q4_k_m.gguf",
                    credit: "S1-mini by Superwhisper, from Qwen3-0.6B by Alibaba Cloud (Apache-2.0)",
                },
            },
            Self::Cleanup1 => CleanupSpec {
                name: "Spokenly Cleanup 1",
                languages: "7 languages",
                brief: "Tidies speech in several languages, without lists.",
                tags: &["Fast"],
                about: "Made to tidy dictation, and nearly as fast as S1-mini. The best choice for German, Spanish, French, Russian, Chinese and Japanese. Does not make lists or lay out emails.",
                prompt: CleanupPrompt::Fields,
                file: ModelFile {
                    path: "cleanup/cleanup-1-q8_0.gguf",
                    size: 639_442_784,
                    sha256: "66509e0fe1578d2ac4b0773c79a6c83e8d6f218618dfe11e4532beacd999b6e8",
                    url: "https://huggingface.co/spokenly/cleanup-1-gguf/resolve/79936c95e5c0ea9162ae7a435e64cb3127020e36/cleanup-1-q8_0.gguf",
                    credit: "Cleanup 1 by Spokenly, from Qwen3-0.6B by Alibaba Cloud (Apache-2.0)",
                },
            },
            Self::Qwen2b => CleanupSpec {
                name: "Qwen 3.5 2B",
                languages: "Many languages",
                brief: "Tidies dictation and follows your own instructions.",
                tags: &["Custom instructions"],
                about: "A general model by Alibaba Cloud. A middle choice for speed. In other languages it sometimes gives up, and you get the text as you said it.",
                prompt: CleanupPrompt::Instructions,
                file: ModelFile {
                    path: "cleanup/Qwen3.5-2B-Q4_K_M.gguf",
                    size: 1_280_835_840,
                    sha256: "aaf42c8b7c3cab2bf3d69c355048d4a0ee9973d48f16c731c0520ee914699223",
                    url: "https://huggingface.co/unsloth/Qwen3.5-2B-GGUF/resolve/f6d5376be1edb4d416d56da11e5397a961aca8ae/Qwen3.5-2B-Q4_K_M.gguf",
                    credit: "Qwen3.5-2B by Alibaba Cloud, GGUF by Unsloth (Apache-2.0)",
                },
            },
            Self::Qwen4b => CleanupSpec {
                name: "Qwen 3.5 4B",
                languages: "Many languages",
                brief: "Knows more languages, and needs 3 GB of free memory.",
                tags: &["Custom instructions"],
                about: "The larger Qwen, for languages the smaller models do not know. Needs a fast processor and 3 GB of free memory.",
                prompt: CleanupPrompt::Instructions,
                file: ModelFile {
                    path: "cleanup/Qwen3.5-4B-Q4_K_M.gguf",
                    size: 2_740_937_888,
                    sha256: "00fe7986ff5f6b463e62455821146049db6f9313603938a70800d1fb69ef11a4",
                    url: "https://huggingface.co/unsloth/Qwen3.5-4B-GGUF/resolve/e87f176479d0855a907a41277aca2f8ee7a09523/Qwen3.5-4B-Q4_K_M.gguf",
                    credit: "Qwen3.5-4B by Alibaba Cloud, GGUF by Unsloth (Apache-2.0)",
                },
            },
        }
    }

    pub fn name(self) -> &'static str {
        self.spec().name
    }

    /// Whether it can follow a user's own instructions. The small models
    /// were trained only to tidy.
    pub fn follows_instructions(self) -> bool {
        self.spec().prompt == CleanupPrompt::Instructions
    }

    pub fn file(self) -> ModelFile {
        self.spec().file
    }
}

impl fmt::Display for CleanupModel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for CleanupModel {
    type Err = String;

    /// Parses an [`id`](Self::id).
    fn from_str(id: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|model| model.id() == id)
            .ok_or_else(|| {
                let ids = Self::ALL.map(Self::id);
                format!(
                    "unknown cleanup model {id:?}; try one of {}",
                    ids.join(", ")
                )
            })
    }
}

/// What downloads, and deletes, as one: a speech model with the files it
/// needs, or a cleanup model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Pack {
    Speech(SpeechModel),
    Cleanup(CleanupModel),
}

impl Pack {
    /// Every pack, in the order the app lists them.
    pub fn all() -> impl Iterator<Item = Self> {
        SpeechModel::ALL
            .into_iter()
            .map(Self::Speech)
            .chain(CleanupModel::ALL.map(Self::Cleanup))
    }

    /// The model's id, in settings files and on the command line.
    pub fn id(self) -> &'static str {
        match self {
            Self::Speech(speech) => speech.id(),
            Self::Cleanup(cleanup) => cleanup.id(),
        }
    }

    /// Every file it needs. A speech model needs [`SHARED`] too.
    pub fn files(self) -> Vec<ModelFile> {
        match self {
            Self::Speech(speech) => SHARED.into_iter().chain([speech.file()]).collect(),
            Self::Cleanup(cleanup) => vec![cleanup.file()],
        }
    }

    /// Removes its own files, with any part-downloaded ones, but not the
    /// [`SHARED`] files other speech models need. Removing one that is not
    /// there succeeds.
    pub fn delete(self, models: &Path) -> io::Result<()> {
        let removed = match self {
            Self::Speech(speech) => fs::remove_dir_all(speech.dir(models)),
            Self::Cleanup(cleanup) => {
                let file = cleanup.file();
                fs::remove_file(file.local_path(models))
                    .or_else(not_found_is_fine)
                    .and_then(|()| fs::remove_file(file.part_path(models)))
            }
        };
        removed.or_else(not_found_is_fine)
    }
}

fn not_found_is_fine(error: io::Error) -> io::Result<()> {
    if error.kind() == io::ErrorKind::NotFound {
        Ok(())
    } else {
        Err(error)
    }
}

impl From<SpeechModel> for Pack {
    fn from(speech: SpeechModel) -> Self {
        Self::Speech(speech)
    }
}

impl From<CleanupModel> for Pack {
    fn from(cleanup: CleanupModel) -> Self {
        Self::Cleanup(cleanup)
    }
}

impl FromStr for Pack {
    type Err = String;

    /// Parses an [`id`](Self::id).
    fn from_str(id: &str) -> Result<Self, String> {
        if let Ok(cleanup) = id.parse() {
            return Ok(Self::Cleanup(cleanup));
        }
        id.parse().map(Self::Speech).map_err(|error| {
            let ids = CleanupModel::ALL.map(CleanupModel::id);
            format!("{error}, or for cleanup {}", ids.join(", "))
        })
    }
}

impl fmt::Display for Pack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Speech(speech) => speech.fmt(f),
            Self::Cleanup(cleanup) => cleanup.fmt(f),
        }
    }
}

impl ModelFile {
    pub fn local_path(&self, models: &Path) -> PathBuf {
        models.join(self.path)
    }

    fn part_path(&self, models: &Path) -> PathBuf {
        models.join(format!("{}.part", self.path))
    }

    /// Whether the verified file is in place. Only a verified download gets
    /// the final name, so a size check is enough here.
    pub fn is_installed(&self, models: &Path) -> bool {
        fs::metadata(self.local_path(models)).is_ok_and(|meta| meta.len() == self.size)
    }
}

/// The files `pack` needs that are not installed yet. Monday can run it
/// once none are missing.
pub fn missing(models: &Path, pack: Pack) -> Vec<ModelFile> {
    pack.files()
        .into_iter()
        .filter(|file| !file.is_installed(models))
        .collect()
}

/// Bytes downloaded so far, across every file of one [`download`] call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
}

impl Progress {
    pub fn fraction(self) -> f32 {
        if self.total == 0 {
            1.0
        } else {
            #[expect(clippy::cast_precision_loss, reason = "a progress bar")]
            let fraction = self.done as f32 / self.total as f32;
            fraction.min(1.0)
        }
    }
}

#[derive(Debug)]
pub enum DownloadError {
    Http {
        file: &'static str,
        error: String,
    },
    Io {
        file: &'static str,
        error: io::Error,
    },
    /// The file arrived but does not match the manifest. It was deleted.
    Corrupt {
        file: &'static str,
    },
    Cancelled,
}

impl fmt::Display for DownloadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Http { file, error } => write!(f, "downloading {file} failed: {error}"),
            Self::Io { file, error } => write!(f, "saving {file} failed: {error}"),
            Self::Corrupt { file } => write!(
                f,
                "{file} did not match its checksum; it was deleted, so try again"
            ),
            Self::Cancelled => f.write_str("the download was cancelled"),
        }
    }
}

impl std::error::Error for DownloadError {}

/// Downloads `files` into `models`, skipping any already installed.
///
/// `progress` is called often; `cancel` is checked between reads. Safe to
/// call again after any failure: completed files are kept, and a partial
/// file resumes where it stopped.
pub fn download(
    models: &Path,
    files: &[ModelFile],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
) -> Result<(), DownloadError> {
    let files: Vec<ModelFile> = files
        .iter()
        .copied()
        .filter(|file| !file.is_installed(models))
        .collect();
    let mut state = Progress {
        done: 0,
        total: files.iter().map(|file| file.size).sum(),
    };
    progress(state);
    for file in files {
        download_one(models, &file, cancel, &mut |delta| {
            state.done = state.done.saturating_add_signed(delta);
            progress(state);
        })?;
    }
    Ok(())
}

fn download_one(
    models: &Path,
    file: &ModelFile,
    cancel: &AtomicBool,
    advance: &mut dyn FnMut(i64),
) -> Result<(), DownloadError> {
    let io_error = |error| DownloadError::Io {
        file: file.path,
        error,
    };
    let part = file.part_path(models);
    if let Some(dir) = part.parent() {
        fs::create_dir_all(dir).map_err(io_error)?;
    }
    let mut have = fs::metadata(&part).map_or(0, |meta| meta.len());
    if have > file.size {
        have = 0;
    }
    advance(signed(have));
    if have < file.size {
        fetch(file, &part, have, cancel, advance)?;
    }
    let digest = sha256_file(&part).map_err(io_error)?;
    let size = fs::metadata(&part).map_err(io_error)?.len();
    if size != file.size || digest != file.sha256 {
        let _ = fs::remove_file(&part);
        return Err(DownloadError::Corrupt { file: file.path });
    }
    fs::rename(&part, file.local_path(models)).map_err(io_error)
}

/// Appends the rest of the file to `part`, from byte `have`.
fn fetch(
    file: &ModelFile,
    part: &Path,
    have: u64,
    cancel: &AtomicBool,
    advance: &mut dyn FnMut(i64),
) -> Result<(), DownloadError> {
    let http_error = |error: ureq::Error| DownloadError::Http {
        file: file.path,
        error: error.to_string(),
    };
    let io_error = |error| DownloadError::Io {
        file: file.path,
        error,
    };
    let mut request = ureq::get(file.url);
    if have > 0 {
        request = request.header("Range", format!("bytes={have}-"));
    }
    let mut response = request.call().map_err(http_error)?;
    // 206 continues the part. Anything else (200) is the whole file: start
    // the part again.
    let resumed = response.status() == 206;
    match (have, resumed) {
        (0, _) => log::info!("{}: downloading", file.path),
        (_, true) => log::info!("{}: resuming at byte {have}", file.path),
        (_, false) => log::info!("{}: the server ignored the range; starting over", file.path),
    }
    let mut out = OpenOptions::new()
        .create(true)
        .write(true)
        .append(resumed)
        .truncate(!resumed)
        .open(part)
        .map_err(io_error)?;
    if !resumed {
        advance(-signed(have));
    }
    let mut body = response.body_mut().as_reader();
    let mut buffer = vec![0; 256 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(DownloadError::Cancelled);
        }
        let read = body.read(&mut buffer).map_err(io_error)?;
        if read == 0 {
            break;
        }
        out.write_all(&buffer[..read]).map_err(io_error)?;
        advance(signed(read as u64));
    }
    out.sync_all().map_err(io_error)
}

fn signed(bytes: u64) -> i64 {
    i64::try_from(bytes).unwrap_or(i64::MAX)
}

fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let mut hex = String::with_capacity(64);
    for byte in hasher.finalize() {
        use std::fmt::Write as _;
        let _ = write!(hex, "{byte:02x}");
    }
    Ok(hex)
}
