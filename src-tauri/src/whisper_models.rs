use crate::commands::{err_str, AppState};
use notula_store::AppSettings;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};

const CLI: &str = "whisper-cli.exe";
const CANCELLED: &str = "Unduhan dibatalkan.";

struct Download {
    file: &'static str,
    url: &'static str,
    bytes: u64,
    /// Published by GitHub and Hugging Face. Anything else is thrown away.
    sha256: &'static str,
}

struct CatalogEntry {
    label: &'static str,
    note: &'static str,
    recommended: bool,
    download: Download,
}

/// The program that runs the models. Fetched together with the first model.
const ENGINE: Download = Download {
    file: "whisper-bin-x64.zip",
    url: "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip",
    bytes: 9_168_428,
    sha256: "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b",
};

const CATALOG: &[CatalogEntry] = &[
    CatalogEntry {
        label: "Ringan",
        note: "Tangkapan Bahasa Indonesia cukup baik. Prosesnya kira-kira selama rapatnya.",
        recommended: true,
        download: Download {
            file: "ggml-small-q5_1.bin",
            url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin",
            bytes: 190_085_487,
            sha256: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
        },
    },
    CatalogEntry {
        label: "Lebih akurat",
        note: "Untuk komputer kencang. Di laptop biasa bisa beberapa kali lebih lama dari rapatnya.",
        recommended: false,
        download: Download {
            file: "ggml-large-v3-turbo-q5_0.bin",
            url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin",
            bytes: 574_041_195,
            sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
        },
    },
    CatalogEntry {
        label: "Paling kecil",
        note: "Paling cepat, tetapi sering salah dengar. Cukup untuk catatan kasar.",
        recommended: false,
        download: Download {
            file: "ggml-base-q5_1.bin",
            url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base-q5_1.bin",
            bytes: 59_707_625,
            sha256: "422f1ae452ade6f30a004d7e5c6a43195e4433bc370bf23fac9cc591f01a8898",
        },
    },
];

/// Other model files people commonly have, most accurate first.
const RANKING: &[&str] = &[
    "ggml-large-v3.bin",
    "ggml-large-v3-q5_0.bin",
    "ggml-large-v3-turbo.bin",
    "ggml-large-v3-turbo-q8_0.bin",
    "ggml-large-v3-turbo-q5_0.bin",
    "ggml-medium.bin",
    "ggml-medium-q5_0.bin",
    "ggml-small.bin",
    "ggml-small-q8_0.bin",
    "ggml-small-q5_1.bin",
    "ggml-base.bin",
    "ggml-base-q8_0.bin",
    "ggml-base-q5_1.bin",
];

#[derive(Debug, Clone, Serialize)]
pub struct WhisperModel {
    file: String,
    label: String,
    note: String,
    recommended: bool,
    /// What pressing "install" downloads, including the program when it is missing.
    bytes: u64,
    path: Option<String>,
    active: bool,
    /// Downloaded by this app, so it may also be deleted by it.
    removable: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct LocalWhisperStatus {
    /// Both the program and a model are present.
    ready: bool,
    cli_found: bool,
    active_model: Option<String>,
    models: Vec<WhisperModel>,
}

#[derive(Debug, Clone, Serialize)]
struct DownloadProgress {
    file: String,
    received: u64,
    total: u64,
}

pub struct LocalWhisper {
    pub cli: Option<PathBuf>,
    pub model: Option<PathBuf>,
}

impl LocalWhisper {
    pub fn ready(&self) -> bool {
        self.cli.is_some() && self.model.is_some()
    }
}

fn search_dirs(data_dir: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![data_dir.join("models"), data_dir.join("whisper")];
    if let Some(exe_dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
    {
        dirs.push(exe_dir.join("whisper"));
        dirs.push(exe_dir);
    }
    dirs
}

fn find_in(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    dirs.iter().map(|d| d.join(name)).find(|p| p.is_file())
}

/// What the user chose in settings, otherwise the best thing already on this computer.
pub fn locate(data_dir: &Path, settings: &AppSettings) -> LocalWhisper {
    let dirs = search_dirs(data_dir);
    let chosen = |p: &Option<String>| {
        p.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .filter(|p| p.is_file())
    };
    let on_path = || {
        std::env::split_paths(&std::env::var_os("PATH")?)
            .map(|d| d.join(CLI))
            .find(|p| p.is_file())
    };
    LocalWhisper {
        cli: chosen(&settings.stt.local_cli_path)
            .or_else(|| find_in(&dirs, CLI))
            .or_else(on_path),
        model: chosen(&settings.stt.local_model_path)
            .or_else(|| RANKING.iter().find_map(|n| find_in(&dirs, n))),
    }
}

#[tauri::command]
pub fn get_local_whisper(state: State<'_, AppState>) -> Result<LocalWhisperStatus, String> {
    let settings = state.store.get_settings().map_err(err_str)?;
    let found = locate(&state.data_dir, &settings);
    let dirs = search_dirs(&state.data_dir);
    let engine_bytes = if found.cli.is_some() { 0 } else { ENGINE.bytes };
    let own_dir = state.data_dir.join("models");
    let models = CATALOG
        .iter()
        .map(|c| {
            let path = find_in(&dirs, c.download.file);
            WhisperModel {
                file: c.download.file.into(),
                label: c.label.into(),
                note: c.note.into(),
                recommended: c.recommended,
                bytes: c.download.bytes + engine_bytes,
                active: path.is_some() && path == found.model,
                removable: path.as_ref().is_some_and(|p| p.starts_with(&own_dir)),
                path: path.map(|p| p.to_string_lossy().into_owned()),
            }
        })
        .collect();
    Ok(LocalWhisperStatus {
        ready: found.ready(),
        cli_found: found.cli.is_some(),
        active_model: found
            .model
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())),
        models,
    })
}

/// Everything one model needs, in one step. Returns the path of the model.
#[tauri::command]
pub async fn download_whisper_model(
    app: AppHandle,
    state: State<'_, AppState>,
    file: String,
) -> Result<String, String> {
    let state = state.inner();
    let model = &CATALOG
        .iter()
        .find(|c| c.download.file == file)
        .ok_or("Model tidak dikenal.")?
        .download;
    if state.downloading.swap(true, Ordering::SeqCst) {
        return Err("Masih ada unduhan yang berjalan.".into());
    }
    state.cancel_download.store(false, Ordering::SeqCst);
    let result = install(&app, state, model).await;
    state.downloading.store(false, Ordering::SeqCst);
    result.map(|p| p.to_string_lossy().into_owned())
}

async fn install(app: &AppHandle, state: &AppState, model: &Download) -> Result<PathBuf, String> {
    let settings = state.store.get_settings().map_err(err_str)?;
    let needs_engine = locate(&state.data_dir, &settings).cli.is_none();
    let total = model.bytes + if needs_engine { ENGINE.bytes } else { 0 };
    let report = |received: u64| {
        let _ = app.emit(
            "model-download",
            DownloadProgress {
                file: model.file.into(),
                received,
                total,
            },
        );
    };
    let models_dir = state.data_dir.join("models");
    let mut done = 0;
    if needs_engine {
        let zip = fetch(&ENGINE, &models_dir, &state.cancel_download, report).await?;
        done = ENGINE.bytes;
        let engine_dir = state.data_dir.join("whisper");
        let unpacked = unpack_engine(&zip, &engine_dir);
        let _ = std::fs::remove_file(&zip);
        unpacked?;
    }
    fetch(model, &models_dir, &state.cancel_download, |n| report(done + n)).await
}

/// Download to `<file>.part` and rename once the checksum matches. A broken connection
/// continues where it stopped next time. Cancelling removes the partial file.
async fn fetch(
    d: &Download,
    dir: &Path,
    cancel: &AtomicBool,
    report: impl Fn(u64),
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(err_str)?;
    let dest = dir.join(d.file);
    let part = dir.join(format!("{}.part", d.file));
    let mut received = std::fs::metadata(&part).map_or(0, |m| m.len());
    if received > d.bytes {
        received = 0;
    }

    if received < d.bytes {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .read_timeout(Duration::from_secs(60))
            .build()
            .map_err(err_str)?;
        let mut req = client.get(d.url);
        if received > 0 {
            req = req.header(reqwest::header::RANGE, format!("bytes={received}-"));
        }
        let mut resp = req
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| format!("Unduhan gagal dimulai. Cek koneksi internet. ({e})"))?;
        let resuming = resp.status() == reqwest::StatusCode::PARTIAL_CONTENT;
        if !resuming {
            received = 0;
        }
        let mut out = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(resuming)
            .truncate(!resuming)
            .open(&part)
            .map_err(err_str)?;
        let mut reported = 0;
        while let Some(bytes) = resp.chunk().await.map_err(|_| {
            "Koneksi terputus. Tekan Unduh lagi untuk melanjutkan dari titik terakhir.".to_string()
        })? {
            if cancel.load(Ordering::Relaxed) {
                drop(out);
                let _ = std::fs::remove_file(&part);
                return Err(CANCELLED.into());
            }
            out.write_all(&bytes)
                .map_err(|e| format!("Gagal menulis ke disk. Cek sisa ruang. ({e})"))?;
            received += bytes.len() as u64;
            if received - reported > 1_000_000 {
                reported = received;
                report(received);
            }
        }
        out.flush().map_err(err_str)?;
    }

    let (path, expected) = (part.clone(), d.sha256);
    let intact = tokio::task::spawn_blocking(move || sha256_hex(&path).map(|h| h == expected))
        .await
        .map_err(err_str)?
        .map_err(err_str)?;
    if !intact {
        let _ = std::fs::remove_file(&part);
        return Err("File yang diunduh rusak, jadi dihapus lagi. Coba unduh ulang.".into());
    }
    std::fs::rename(&part, &dest).map_err(err_str)?;
    Ok(dest)
}

fn sha256_hex(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Only the transcriber and its libraries, without the folders inside the archive.
fn unpack_engine(zip: &Path, dir: &Path) -> Result<(), String> {
    let file = std::fs::File::open(zip).map_err(err_str)?;
    let mut archive = zip::ZipArchive::new(file).map_err(err_str)?;
    std::fs::create_dir_all(dir).map_err(err_str)?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(err_str)?;
        let Some(name) = entry
            .enclosed_name()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        else {
            continue;
        };
        if entry.is_file() && (name == CLI || name.ends_with(".dll")) {
            let mut out = std::fs::File::create(dir.join(&name)).map_err(err_str)?;
            std::io::copy(&mut entry, &mut out).map_err(err_str)?;
        }
    }
    if dir.join(CLI).is_file() {
        Ok(())
    } else {
        Err("Mesin transkripsi tidak ada di dalam unduhan.".into())
    }
}

/// Frees disk space. Files the user put elsewhere are never touched.
#[tauri::command]
pub fn delete_whisper_model(state: State<'_, AppState>, file: String) -> Result<(), String> {
    if !CATALOG.iter().any(|c| c.download.file == file) {
        return Err("Model tidak dikenal.".into());
    }
    if state.processing.load(Ordering::SeqCst) {
        return Err("Model sedang dipakai. Tunggu sampai transkripsi selesai.".into());
    }
    std::fs::remove_file(state.data_dir.join("models").join(&file))
        .map_err(|e| format!("Model tidak bisa dihapus: {e}"))
}

#[tauri::command]
pub fn cancel_model_download(state: State<'_, AppState>) {
    state.cancel_download.store(true, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_the_best_model_unless_one_was_chosen() {
        let dir = std::env::temp_dir().join(format!("notula-models-{}", std::process::id()));
        let models = dir.join("models");
        std::fs::create_dir_all(&models).unwrap();
        for f in ["ggml-base.bin", "ggml-small-q5_1.bin"] {
            std::fs::write(models.join(f), b"x").unwrap();
        }
        let mut settings = AppSettings::default();
        let pick = |s: &AppSettings| locate(&dir, s).model.unwrap();
        assert!(pick(&settings).ends_with("ggml-small-q5_1.bin"));

        settings.stt.local_model_path =
            Some(models.join("ggml-base.bin").to_string_lossy().into_owned());
        assert!(pick(&settings).ends_with("ggml-base.bin"));

        // A chosen file that has since been deleted must not block transcription.
        settings.stt.local_model_path = Some("C:/tidak/ada.bin".into());
        assert!(pick(&settings).ends_with("ggml-small-q5_1.bin"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unpacking_takes_only_the_program_and_stays_in_its_folder() {
        let dir = std::env::temp_dir().join(format!("notula-engine-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let zip_path = dir.join("e.zip");
        let mut w = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        for name in ["Release/whisper-cli.exe", "Release/ggml.dll", "Release/bench.exe", "../evil.dll"] {
            w.start_file(name, opts).unwrap();
            w.write_all(b"x").unwrap();
        }
        w.finish().unwrap();
        let out = dir.join("whisper");
        unpack_engine(&zip_path, &out).unwrap();
        let mut names: Vec<_> = std::fs::read_dir(&out)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, ["ggml.dll", "whisper-cli.exe"]);
        assert!(!dir.join("evil.dll").exists());
        assert_eq!(sha256_hex(&out.join("ggml.dll")).unwrap()[..8], *"2d711642");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn every_downloadable_model_is_ranked() {
        assert!(CATALOG.iter().all(|c| RANKING.contains(&c.download.file)));
    }
}
