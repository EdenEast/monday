//! Model download against a local HTTP server: resume, checksum, retry.
//! And the speech model catalogue: folders, ids and deletion.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::thread;

use monday_core::models::{
    self, CleanupModel, DownloadError, ModelFile, Pack, Progress, SpeechEngine, SpeechModel,
};
use sha2::{Digest, Sha256};

/// How the server answers one request.
#[derive(Clone, Copy)]
enum Reply {
    /// Honour a Range header with 206, else send everything with 200.
    Normal,
    /// Ignore Range: always 200 with the whole body.
    IgnoreRange,
    /// Send this many bytes of the body, then drop the connection.
    CutAfter(usize),
}

/// Serves `body` once per reply, in order. Returns the URL and the ranges
/// the client asked for.
fn serve(body: Vec<u8>, replies: Vec<Reply>) -> (String, thread::JoinHandle<Vec<Option<u64>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/model.bin", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        let mut ranges = Vec::new();
        for reply in replies {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut range = None;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                    range = value.trim().trim_end_matches('-').parse::<u64>().ok();
                }
            }
            ranges.push(range);
            let from = match (reply, range) {
                (Reply::IgnoreRange, _) | (_, None) => 0,
                (_, Some(from)) => usize::try_from(from).unwrap(),
            };
            let status = if from > 0 {
                "206 Partial Content"
            } else {
                "200 OK"
            };
            let rest = &body[from..];
            let send = match reply {
                Reply::CutAfter(n) => &rest[..n.min(rest.len())],
                _ => rest,
            };
            let header = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                rest.len()
            );
            stream.write_all(header.as_bytes()).unwrap();
            let _ = stream.write_all(send);
        }
        ranges
    });
    (url, handle)
}

fn file_for(url: String, body: &[u8]) -> ModelFile {
    let hash: String = Sha256::digest(body)
        .iter()
        .fold(String::new(), |hex, b| hex + &format!("{b:02x}"));
    ModelFile {
        path: "test/model.bin",
        size: body.len() as u64,
        sha256: Box::leak(hash.into_boxed_str()),
        url: Box::leak(url.into_boxed_str()),
        credit: "test",
    }
}

fn body() -> Vec<u8> {
    (0..300_000u32).map(|i| (i % 251) as u8).collect()
}

fn run(models: &std::path::Path, file: ModelFile) -> (Result<(), DownloadError>, Vec<Progress>) {
    let mut seen = Vec::new();
    let result = models::download(models, &[file], &AtomicBool::new(false), &mut |p| {
        seen.push(p);
    });
    (result, seen)
}

#[test]
fn downloads_verifies_and_installs() {
    let dir = tempfile::tempdir().unwrap();
    let body = body();
    let (url, server) = serve(body.clone(), vec![Reply::Normal]);
    let file = file_for(url, &body);

    let (result, progress) = run(dir.path(), file);
    result.unwrap();

    assert!(file.is_installed(dir.path()));
    assert_eq!(std::fs::read(file.local_path(dir.path())).unwrap(), body);
    assert_eq!(
        progress.last(),
        Some(&Progress {
            done: body.len() as u64,
            total: body.len() as u64
        })
    );
    assert_eq!(server.join().unwrap(), [None]);
    // Installed files are skipped without any request.
    let (result, _) = run(dir.path(), file);
    result.unwrap();
}

#[test]
fn a_cut_download_resumes_with_a_range_request() {
    let dir = tempfile::tempdir().unwrap();
    let body = body();
    let (url, server) = serve(body.clone(), vec![Reply::CutAfter(100_000), Reply::Normal]);
    let file = file_for(url, &body);

    let (first, _) = run(dir.path(), file);
    assert!(first.is_err(), "a cut connection must fail, not install");
    assert!(!file.is_installed(dir.path()));

    let (second, progress) = run(dir.path(), file);
    second.unwrap();
    assert_eq!(std::fs::read(file.local_path(dir.path())).unwrap(), body);
    assert_eq!(server.join().unwrap(), [None, Some(100_000)]);
    // Progress starts from the bytes already on disk.
    assert_eq!(progress[1].done, 100_000);
}

#[test]
fn a_server_that_ignores_range_restarts_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let body = body();
    let (url, server) = serve(
        body.clone(),
        vec![Reply::CutAfter(50_000), Reply::IgnoreRange],
    );
    let file = file_for(url, &body);

    assert!(run(dir.path(), file).0.is_err());
    let (second, progress) = run(dir.path(), file);
    second.unwrap();
    assert_eq!(std::fs::read(file.local_path(dir.path())).unwrap(), body);
    assert_eq!(server.join().unwrap(), [None, Some(50_000)]);
    assert_eq!(progress.last().unwrap().done, body.len() as u64);
}

#[test]
fn a_wrong_checksum_is_rejected_and_removed() {
    let dir = tempfile::tempdir().unwrap();
    let body = body();
    let (url, server) = serve(body.clone(), vec![Reply::Normal]);
    let mut file = file_for(url, &body);
    file.sha256 = "00";

    let (result, _) = run(dir.path(), file);
    assert!(matches!(result, Err(DownloadError::Corrupt { .. })));
    assert!(!file.is_installed(dir.path()));
    assert_eq!(
        std::fs::read_dir(dir.path().join("test")).unwrap().count(),
        0
    );
    server.join().unwrap();
}

#[test]
fn a_complete_part_is_verified_without_downloading() {
    let dir = tempfile::tempdir().unwrap();
    let body = body();
    // No server: the URL would fail if it were used.
    let file = file_for("http://127.0.0.1:9/never".into(), &body);
    std::fs::create_dir_all(dir.path().join("test")).unwrap();
    std::fs::write(dir.path().join("test/model.bin.part"), &body).unwrap();

    run(dir.path(), file).0.unwrap();
    assert!(file.is_installed(dir.path()));
}

#[test]
fn the_manifest_pins_every_file() {
    let packs = SpeechModel::ALL.map(Pack::from);
    let cleanup = CleanupModel::ALL.map(Pack::from);
    for pack in packs.into_iter().chain(cleanup) {
        for file in pack.files() {
            assert_eq!(file.sha256.len(), 64, "{}", file.path);
            assert!(file.url.starts_with("https://"), "{}", file.path);
            assert!(file.url.contains("/resolve/") || file.url.contains("/v6.2.3/"));
        }
        let dir = tempfile::tempdir().unwrap();
        // Parakeet is three files and a GGUF model one; both need the two
        // shared ones.
        let expected = match pack {
            Pack::Speech(speech) if speech.spec().engine == SpeechEngine::Onnx => 5,
            Pack::Speech(_) => 3,
            Pack::Cleanup(_) => 1,
        };
        assert_eq!(models::missing(dir.path(), pack).len(), expected, "{pack}");
    }
}

#[test]
fn each_speech_model_has_its_own_folder() {
    let models = Path::new("models");
    let mut dirs: Vec<_> = SpeechModel::ALL.iter().map(|m| m.dir(models)).collect();
    dirs.sort();
    dirs.dedup();
    assert_eq!(dirs.len(), SpeechModel::ALL.len());
    for speech in SpeechModel::ALL {
        for file in speech.files() {
            assert!(file.local_path(models).starts_with(speech.dir(models)));
        }
    }
}

#[test]
fn speech_model_ids_match_settings_and_the_command_line() {
    for speech in SpeechModel::ALL {
        let json = serde_json::to_string(&speech).unwrap();
        assert_eq!(json, format!("\"{}\"", speech.id()));
        assert_eq!(speech.id().parse::<SpeechModel>(), Ok(speech));
    }
    assert!("whisper".parse::<SpeechModel>().is_err());
    for cleanup in CleanupModel::ALL {
        let json = serde_json::to_string(&cleanup).unwrap();
        assert_eq!(json, format!("\"{}\"", cleanup.id()));
        assert_eq!(cleanup.id().parse::<Pack>(), Ok(Pack::Cleanup(cleanup)));
    }
}

#[test]
fn only_models_this_build_can_run_are_offered() {
    let offered: Vec<_> = SpeechModel::available().collect();
    assert!(offered.contains(&SpeechModel::default()));
    assert_eq!(
        offered.contains(&SpeechModel::CohereV2),
        cfg!(feature = "transcribe")
    );
}

#[test]
fn ultra_moves_out_of_the_old_asr_folder_without_downloading_again() {
    let dir = tempfile::tempdir().unwrap();
    let models = dir.path();
    let ultra = SpeechModel::ParakeetUltra;
    let old = models.join("asr");
    std::fs::create_dir_all(&old).unwrap();
    for file in ultra.files() {
        let name = file.path.rsplit_once('/').unwrap().1;
        std::fs::write(old.join(name), name).unwrap();
    }

    models::move_old_folders(models).unwrap();

    assert!(!old.exists());
    for file in ultra.files() {
        let name = file.path.rsplit_once('/').unwrap().1;
        assert_eq!(
            std::fs::read_to_string(file.local_path(models)).unwrap(),
            name
        );
    }
    // Again, and on a fresh install: nothing to do.
    models::move_old_folders(models).unwrap();
    let fresh = tempfile::tempdir().unwrap();
    models::move_old_folders(fresh.path()).unwrap();
    assert!(!fresh.path().join("speech").exists());
}

#[test]
fn deleting_a_pack_removes_its_own_files_and_tolerates_absence() {
    let dir = tempfile::tempdir().unwrap();
    let models = dir.path();
    let speech = SpeechModel::ParakeetV2;
    let encoder = speech.files()[0];
    let cleanup = CleanupModel::S1Mini.file().local_path(models);
    let shared = models::VAD.local_path(models);
    for file in [&encoder.local_path(models), &cleanup, &shared] {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "x").unwrap();
    }
    std::fs::write(cleanup.with_extension("gguf.part"), "x").unwrap();

    for pack in [Pack::Speech(speech), CleanupModel::S1Mini.into()] {
        pack.delete(models).unwrap();
        pack.delete(models).unwrap();
    }
    assert!(!speech.dir(models).exists());
    assert_eq!(
        std::fs::read_dir(cleanup.parent().unwrap())
            .unwrap()
            .count(),
        0
    );
    // Other speech models still need it.
    assert!(shared.exists());
}
