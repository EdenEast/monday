//! Model files (D9): a manifest compiled into the app, and a downloader.
//!
//! The speech model is a choice ([`SpeechModel`]); diarization and voice
//! detection ([`SHARED`]) are the same whichever speech model runs. The
//! dictation cleanup model ([`CLEANUP`]) is optional. A [`Pack`] is what
//! downloads and deletes as one.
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

/// The three files of a Parakeet TDT int8 export, as `parakeet-rs` loads
/// them from one folder. `$base` is the export's URL at a pinned commit.
macro_rules! tdt_files {
    (
        folder: $folder:literal,
        base: $base:literal,
        credit: $credit:expr,
        encoder: ($encoder_size:literal, $encoder_sha:literal),
        decoder: ($decoder_size:literal, $decoder_sha:literal),
        vocab: ($vocab_size:literal, $vocab_sha:literal) $(,)?
    ) => {
        [
            ModelFile {
                path: concat!($folder, "/encoder-model.int8.onnx"),
                size: $encoder_size,
                sha256: $encoder_sha,
                url: concat!($base, "encoder-model.int8.onnx"),
                credit: $credit,
            },
            ModelFile {
                path: concat!($folder, "/decoder_joint-model.int8.onnx"),
                size: $decoder_size,
                sha256: $decoder_sha,
                url: concat!($base, "decoder_joint-model.int8.onnx"),
                credit: $credit,
            },
            ModelFile {
                path: concat!($folder, "/vocab.txt"),
                size: $vocab_size,
                sha256: $vocab_sha,
                url: concat!($base, "vocab.txt"),
                credit: $credit,
            },
        ]
    };
}

/// Parakeet TDT 0.6B v3, Ultra fine-tune, int8 (D8).
///
/// This int8 export is a third-party upload. The hash pins its content, not
/// its provenance; we plan to quantise and host our own copy before release.
const ULTRA: [ModelFile; 3] = tdt_files! {
    folder: "speech/parakeet-ultra",
    base: "https://huggingface.co/Masterx/parakeet-tdt-0.6b-ultra-onnx/resolve/99b09f030a5a6efeaa13cf2cf54592100ce2c3f1/",
    credit: "Parakeet TDT 0.6B v3 by NVIDIA, Ultra fine-tune by Moondream (CC-BY-4.0)",
    encoder: (652_183_214, "46e78f85f1ae43b43bd359889c966da5c7ca401df60a42eeffc2e7699b357ba6"),
    decoder: (18_202_004, "2276a335d4c8dc48686e931475a634595954956427d485830e1214c0d1a18d07"),
    vocab: (93_939, "d58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d"),
};

/// NVIDIA's Parakeet TDT 0.6B v3, int8, exported by Ivan Stupakov.
const V3: [ModelFile; 3] = tdt_files! {
    folder: "speech/parakeet-v3",
    base: "https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx/resolve/8f23f0c03c8761650bdb5b40aaf3e40d2c15f1ce/",
    credit: "Parakeet TDT 0.6B v3 by NVIDIA, ONNX export by Ivan Stupakov (CC-BY-4.0)",
    encoder: (652_183_999, "6139d2fa7e1b086097b277c7149725edbab89cc7c7ae64b23c741be4055aff09"),
    decoder: (18_202_004, "eea7483ee3d1a30375daedc8ed83e3960c91b098812127a0d99d1c8977667a70"),
    vocab: (93_939, "d58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d"),
};

/// NVIDIA's English-only Parakeet TDT 0.6B v2, int8, exported by Ivan Stupakov.
const V2: [ModelFile; 3] = tdt_files! {
    folder: "speech/parakeet-v2",
    base: "https://huggingface.co/istupakov/parakeet-tdt-0.6b-v2-onnx/resolve/0bbb45a3365852604aef28b538a8f066f4ccaa85/",
    credit: "Parakeet TDT 0.6B v2 by NVIDIA, ONNX export by Ivan Stupakov (CC-BY-4.0)",
    encoder: (652_184_014, "3e0581fda6ab843888b51e56d7ee78b6d5bc3237ec113af1f732d1d5286aa155"),
    decoder: (8_998_286, "a449f49acd68979d418651dd2dcb737cc0f1bf0225e009e29ee326354edbf7d3"),
    vocab: (9_384, "ec182b70dd42113aff6c5372c75cac58c952443eb22322f57bbd7f53977d497d"),
};

/// Orukeet v0.1.0, a community fine-tune of Parakeet v3, int8, with its
/// decoder and joiner combined into one graph.
const ORUKEET: [ModelFile; 3] = tdt_files! {
    folder: "speech/orukeet",
    base: "https://huggingface.co/oruk/orukeet/resolve/eac739d754bb171287930e6e63386f5b88f8179e/onnx/combined-v0.1.0-int8/",
    credit: "Orukeet by Oruk, from Parakeet TDT 0.6B v3 by NVIDIA (CC-BY-SA-4.0)",
    encoder: (653_182_378, "7b55f2a504a20a8e462899f5befd45f4a1784948d76ed0127902d9cf39405487"),
    decoder: (18_202_844, "95d3b1f53f9aadc5ef58e63664a3681a2184ee228b5010e1ef975a1c4ea8318a"),
    vocab: (93_939, "d58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d"),
};

/// A speech-to-text model Monday can download and run. Each is a Parakeet
/// TDT 0.6B export that `parakeet-rs` loads the same way, so trying another
/// one is a download, not new code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SpeechModel {
    #[default]
    ParakeetUltra,
    ParakeetV3,
    ParakeetV2,
    Orukeet,
}

impl SpeechModel {
    /// Every model, in the order the app lists them.
    pub const ALL: [Self; 4] = [
        Self::ParakeetUltra,
        Self::ParakeetV3,
        Self::ParakeetV2,
        Self::Orukeet,
    ];

    /// The name in settings files and on the command line.
    pub fn id(self) -> &'static str {
        match self {
            Self::ParakeetUltra => "parakeet-ultra",
            Self::ParakeetV3 => "parakeet-v3",
            Self::ParakeetV2 => "parakeet-v2",
            Self::Orukeet => "orukeet",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::ParakeetUltra => "Parakeet Ultra",
            Self::ParakeetV3 => "Parakeet TDT v3",
            Self::ParakeetV2 => "Parakeet TDT v2",
            Self::Orukeet => "Orukeet",
        }
    }

    pub fn languages(self) -> &'static str {
        match self {
            Self::ParakeetV2 => "English",
            Self::ParakeetUltra | Self::ParakeetV3 | Self::Orukeet => "25 European languages",
        }
    }

    /// One or two sentences on when to pick it.
    pub fn about(self) -> &'static str {
        match self {
            Self::ParakeetUltra => {
                "Moondream's fine-tune of Parakeet v3. Fast and accurate for clear speech. Monday's default."
            }
            Self::ParakeetV3 => {
                "NVIDIA's original multilingual Parakeet. Worth trying if Ultra mishears someone."
            }
            Self::ParakeetV2 => "English only. Some find it steadier than v3 on English speech.",
            Self::Orukeet => {
                "A community fine-tune of Parakeet v3, trained on different data. Same speed."
            }
        }
    }

    pub fn files(self) -> [ModelFile; 3] {
        match self {
            Self::ParakeetUltra => ULTRA,
            Self::ParakeetV3 => V3,
            Self::ParakeetV2 => V2,
            Self::Orukeet => ORUKEET,
        }
    }

    /// The folder `parakeet-rs` loads the model from.
    pub fn dir(self, models: &Path) -> PathBuf {
        let [encoder, ..] = self.files();
        let folder = encoder
            .path
            .rsplit_once('/')
            .map_or("", |(folder, _)| folder);
        models.join(folder)
    }

    /// Bytes on disk once downloaded.
    pub fn size(self) -> u64 {
        self.files().iter().map(|file| file.size).sum()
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
                let ids: Vec<&str> = Self::ALL.iter().map(|model| model.id()).collect();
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

/// Diarization: Streaming Sortformer v3 (Nemotron-3 Diarization).
pub const DIARIZER: ModelFile = ModelFile {
    path: "diar/nemotron3_diar_v3.onnx",
    size: 402_167_515,
    sha256: "c32d6056f1ca52bdd50a74e1e7c66d91e5147bc29f19ffa4c39cbe5452397d15",
    url: "https://huggingface.co/altunenes/parakeet-rs/resolve/26684938ff242cb4f7a65fad712476c6015a4477/nemotron-3-diarization/nemotron3_diar_v3.onnx",
    credit: "Streaming Sortformer v3 by NVIDIA (OpenMDW-1.1)",
};

/// Voice activity detection: Silero VAD v6.2.3.
pub const VAD: ModelFile = ModelFile {
    path: "vad/silero_vad.onnx",
    size: 2_327_524,
    sha256: "1a153a22f4509e292a94e67d6f9b85e8deb25b4988682b7e174c65279d8788e3",
    url: "https://raw.githubusercontent.com/snakers4/silero-vad/v6.2.3/src/silero_vad/data/silero_vad.onnx",
    credit: "Silero VAD by Silero Team (MIT)",
};

/// Files every speech model needs alongside its own.
pub const SHARED: [ModelFile; 2] = [DIARIZER, VAD];

/// Dictation cleanup: S1-mini, `Q4_K_M`. Its licence asks that it is always
/// called "S1-mini" by "Superwhisper", with that capitalisation.
pub const CLEANUP: ModelFile = ModelFile {
    path: "cleanup/s1-mini-q4_k_m.gguf",
    size: 484_219_808,
    sha256: "3b41ebe2502cbd03e811d5d16b022f5ab551eda58d62597d152f89535003c634",
    url: "https://huggingface.co/superwhisper/s1-mini-GGUF/resolve/34add00a48a2e5d24e5a4ee5405a99620a3a240c/s1-mini-q4_k_m.gguf",
    credit: "S1-mini by Superwhisper, from Qwen3-0.6B by Alibaba Cloud (Apache-2.0)",
};

/// What downloads, and deletes, as one: a speech model with the files it
/// needs, or the cleanup model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Pack {
    Speech(SpeechModel),
    Cleanup,
}

impl Pack {
    /// The cleanup model's [`id`](Self::id).
    pub const CLEANUP_ID: &str = "s1-mini";

    /// The name on the command line: a speech model's id, or `s1-mini`.
    pub fn id(self) -> &'static str {
        match self {
            Self::Speech(speech) => speech.id(),
            Self::Cleanup => Self::CLEANUP_ID,
        }
    }

    /// Every file it needs. A speech model needs [`SHARED`] too.
    pub fn files(self) -> Vec<ModelFile> {
        match self {
            Self::Speech(speech) => SHARED.into_iter().chain(speech.files()).collect(),
            Self::Cleanup => vec![CLEANUP],
        }
    }

    /// Removes its own files, with any part-downloaded ones, but not the
    /// [`SHARED`] files other speech models need. Removing one that is not
    /// there succeeds.
    pub fn delete(self, models: &Path) -> io::Result<()> {
        let removed = match self {
            Self::Speech(speech) => fs::remove_dir_all(speech.dir(models)),
            Self::Cleanup => fs::remove_file(CLEANUP.local_path(models))
                .or_else(not_found_is_fine)
                .and_then(|()| fs::remove_file(CLEANUP.part_path(models))),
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

impl FromStr for Pack {
    type Err = String;

    /// Parses an [`id`](Self::id).
    fn from_str(id: &str) -> Result<Self, String> {
        if id == Self::CLEANUP_ID {
            return Ok(Self::Cleanup);
        }
        id.parse()
            .map(Self::Speech)
            .map_err(|error| format!("{error}, or {}", Self::CLEANUP_ID))
    }
}

impl fmt::Display for Pack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Speech(speech) => speech.fmt(f),
            Self::Cleanup => f.write_str("S1-mini"),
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
