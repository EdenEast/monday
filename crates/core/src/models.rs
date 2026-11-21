//! Model files (D9): a manifest compiled into the app, and a downloader.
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
use std::sync::atomic::{AtomicBool, Ordering};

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

/// A file of the Ultra int8 export, pinned to one commit.
macro_rules! ultra_url {
    ($file:literal) => {
        concat!(
            "https://huggingface.co/Masterx/parakeet-tdt-0.6b-ultra-onnx/resolve/",
            "99b09f030a5a6efeaa13cf2cf54592100ce2c3f1/",
            $file
        )
    };
}
const ULTRA_CREDIT: &str =
    "Parakeet TDT 0.6B v3 by NVIDIA, Ultra fine-tune by Moondream (CC-BY-4.0)";

/// Speech-to-text: Parakeet TDT 0.6B v3, Ultra fine-tune, int8 (D8).
///
/// This int8 export is a third-party upload. The hash pins its content, not
/// its provenance; we plan to quantise and host our own copy before release.
pub const ASR: [ModelFile; 3] = [
    ModelFile {
        path: "asr/encoder-model.int8.onnx",
        size: 652_183_214,
        sha256: "46e78f85f1ae43b43bd359889c966da5c7ca401df60a42eeffc2e7699b357ba6",
        url: ultra_url!("encoder-model.int8.onnx"),
        credit: ULTRA_CREDIT,
    },
    ModelFile {
        path: "asr/decoder_joint-model.int8.onnx",
        size: 18_202_004,
        sha256: "2276a335d4c8dc48686e931475a634595954956427d485830e1214c0d1a18d07",
        url: ultra_url!("decoder_joint-model.int8.onnx"),
        credit: ULTRA_CREDIT,
    },
    ModelFile {
        path: "asr/vocab.txt",
        size: 93_939,
        sha256: "d58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d",
        url: ultra_url!("vocab.txt"),
        credit: ULTRA_CREDIT,
    },
];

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

/// Every file the app needs.
pub const MANIFEST: [ModelFile; 5] = [ASR[0], ASR[1], ASR[2], DIARIZER, VAD];

/// The ASR model folder, as `parakeet-rs` loads it.
pub fn asr_dir(models: &Path) -> PathBuf {
    models.join("asr")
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

/// The manifest files that are not installed yet.
pub fn missing(models: &Path) -> Vec<ModelFile> {
    MANIFEST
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
