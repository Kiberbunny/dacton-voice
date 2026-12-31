//! Shared speech pipeline for Windows, Linux and macOS.
//!
//! Recognition uses GigaAM v3 (int8 ONNX, e2e CTC with punctuation) loaded from
//! an external `models/` directory. The embedded Silero VAD model trims silence
//! before and after each phrase. If the GigaAM files are missing, they are
//! downloaded automatically from Hugging Face on first launch.
use flate2::read::GzDecoder;
use std::{
    fs::File,
    io::{BufWriter, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tinyasr::{Vad, VadState};
use transcribe_rs::{SpeechModel, TranscribeOptions, onnx::Quantization, onnx::gigaam::GigaAMModel};

pub const LANG: [&str; 3] = ["ru", "en", "uk"];
pub const RATE: usize = 16_000;
pub const LIMIT: usize = RATE * 300;
pub const MODEL_FILE: &str = "model.int8.onnx";
pub const VOCAB_FILE: &str = "vocab.txt";
const MODEL_URL: &str =
    "https://huggingface.co/istupakov/gigaam-v3-onnx/resolve/main/v3_e2e_ctc.int8.onnx";
const VOCAB_URL: &str =
    "https://huggingface.co/istupakov/gigaam-v3-onnx/resolve/main/v3_e2e_ctc_vocab.txt";
const VAD_CHUNK: usize = 512;
const VAD_THRESHOLD: f32 = 0.35;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelStatus {
    NotReady,
    Downloading { received: u64, total: Option<u64> },
    Ready(PathBuf),
    Failed(String),
}

static STATUS: OnceLock<Mutex<ModelStatus>> = OnceLock::new();
static PREPARE_LOCK: Mutex<()> = Mutex::new(());
static PREPARE_STARTED: AtomicBool = AtomicBool::new(false);

fn status_cell() -> &'static Mutex<ModelStatus> {
    STATUS.get_or_init(|| Mutex::new(ModelStatus::NotReady))
}

fn set_status(status: ModelStatus) {
    *status_cell().lock().unwrap_or_else(|e| e.into_inner()) = status;
}

/// Current model state for UI notifications.
pub fn model_status() -> ModelStatus {
    let current = status_cell().lock().unwrap_or_else(|e| e.into_inner()).clone();
    match current {
        ModelStatus::NotReady => match locate_model_dir() {
            Some(dir) => ModelStatus::Ready(dir),
            None => ModelStatus::NotReady,
        },
        other => other,
    }
}

fn data_models_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(root) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(root).join("SKVOZA VOICE").join("models");
        }
        if let Some(root) = std::env::var_os("APPDATA") {
            return PathBuf::from(root).join("SKVOZA VOICE").join("models");
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(root) = std::env::var_os("XDG_DATA_HOME") {
            return PathBuf::from(root).join("skvoza-voice").join("models");
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join(".local/share/skvoza-voice/models");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join("Library/Application Support/skvoza-voice/models");
        }
    }
    PathBuf::from("models")
}

/// Directories checked for `model.int8.onnx` + `vocab.txt`.
pub fn model_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(custom) = std::env::var_os("SKVOZA_MODELS_DIR") {
        dirs.push(PathBuf::from(custom));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
    {
        dirs.push(parent.join("models"));
        dirs.push(parent.join("models").join("gigaam-v3"));
    }
    let data = data_models_dir();
    dirs.push(data.join("gigaam-v3"));
    dirs.push(data);
    dirs.sort();
    dirs.dedup();
    // Keep the env override and the executable-local folders first.
    if let Some(custom) = std::env::var_os("SKVOZA_MODELS_DIR") {
        let custom = PathBuf::from(custom);
        if let Some(pos) = dirs.iter().position(|p| *p == custom) {
            let path = dirs.remove(pos);
            dirs.insert(0, path);
        }
    }
    dirs
}

fn download_dir() -> PathBuf {
    if let Some(custom) = std::env::var_os("SKVOZA_MODELS_DIR") {
        return PathBuf::from(custom);
    }
    data_models_dir()
}

fn complete(dir: &Path) -> bool {
    dir.join(MODEL_FILE).is_file() && dir.join(VOCAB_FILE).is_file()
}

/// Returns the directory containing the GigaAM v3 int8 files, if present.
pub fn locate_model_dir() -> Option<PathBuf> {
    model_dirs().into_iter().find(|dir| complete(dir))
}

fn unzip(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut buffer = Vec::new();
    GzDecoder::new(data)
        .read_to_end(&mut buffer)
        .map_err(|e| e.to_string())?;
    Ok(buffer)
}

fn append_part(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".part");
    PathBuf::from(name)
}

fn download_file(agent: &ureq::Agent, url: &str, dest: &Path) -> Result<(), String> {
    let response = agent
        .get(url)
        .call()
        .map_err(|e| format!("{e}"))?;
    let total = response
        .header("Content-Length")
        .and_then(|v| v.parse::<u64>().ok());
    let tmp = append_part(dest);
    let mut file = BufWriter::new(
        File::create(&tmp).map_err(|e| format!("не удалось создать {}: {e}", tmp.display()))?,
    );
    let mut reader = response.into_reader();
    let mut buf = vec![0u8; 1024 * 1024];
    let mut received = 0u64;
    let mut reported = 0u64;
    set_status(ModelStatus::Downloading { received: 0, total });
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("ошибка загрузки модели: {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| format!("не удалось записать модель: {e}"))?;
        received += n as u64;
        if received - reported >= 1024 * 1024 {
            reported = received;
            set_status(ModelStatus::Downloading { received, total });
        }
    }
    file.flush()
        .map_err(|e| format!("не удалось сохранить модель: {e}"))?;
    drop(file);
    std::fs::rename(&tmp, dest)
        .map_err(|e| format!("не удалось переименовать {}: {e}", tmp.display()))?;
    Ok(())
}

fn download_with_retry(agent: &ureq::Agent, url: &str, dest: &Path) -> Result<(), String> {
    let mut last = String::new();
    for attempt in 0..3 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_secs(2));
        }
        match download_file(agent, url, dest) {
            Ok(()) => return Ok(()),
            Err(e) => {
                let _ = std::fs::remove_file(append_part(dest));
                last = e;
            }
        }
    }
    Err(last)
}

/// Finds or downloads the GigaAM v3 int8 ONNX model + vocabulary.
pub fn ensure_model() -> Result<PathBuf, String> {
    let _guard = PREPARE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(dir) = locate_model_dir() {
        set_status(ModelStatus::Ready(dir.clone()));
        return Ok(dir);
    }
    let dir = download_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("не удалось создать папку моделей {}: {e}", dir.display()))?;
    let agent = ureq::AgentBuilder::new()
        .user_agent(concat!("skvoza-voice-clean/", env!("CARGO_PKG_VERSION")))
        .timeout_connect(Duration::from_secs(30))
        .timeout_read(Duration::from_secs(60))
        .build();
    set_status(ModelStatus::Downloading {
        received: 0,
        total: None,
    });
    let result: Result<PathBuf, String> = (|| {
        let vocab = dir.join(VOCAB_FILE);
        if !vocab.is_file() {
            download_with_retry(&agent, VOCAB_URL, &vocab)
                .map_err(|e| format!("Не удалось скачать словарь GigaAM v3: {e}"))?;
        }
        let model = dir.join(MODEL_FILE);
        if !model.is_file() {
            download_with_retry(&agent, MODEL_URL, &model)
                .map_err(|e| format!("Не удалось скачать модель GigaAM v3: {e}"))?;
        }
        Ok(dir.clone())
    })();
    match result {
        Ok(dir) if complete(&dir) => {
            set_status(ModelStatus::Ready(dir.clone()));
            Ok(dir)
        }
        Ok(_) => {
            let e = "Файлы модели GigaAM v3 загружены не полностью".to_string();
            set_status(ModelStatus::Failed(e.clone()));
            Err(e)
        }
        Err(e) => {
            set_status(ModelStatus::Failed(e.clone()));
            Err(e)
        }
    }
}

/// Starts the first-launch model download once in the background.
pub fn start_model_prepare() -> bool {
    if let Some(dir) = locate_model_dir() {
        set_status(ModelStatus::Ready(dir));
        return false;
    }
    if PREPARE_STARTED.swap(true, Ordering::AcqRel) {
        return false;
    }
    let spawned = std::thread::Builder::new()
        .name("model-download".into())
        .spawn(|| {
            let _ = ensure_model();
        })
        .is_ok();
    if !spawned {
        PREPARE_STARTED.store(false, Ordering::Release);
    }
    spawned
}

fn load_vad() -> Result<&'static Vad, String> {
    static VAD: OnceLock<Result<Vad, String>> = OnceLock::new();
    VAD.get_or_init(|| {
        let bytes = unzip(include_bytes!("../models/silero_vad.onnx.gz"))?;
        Vad::from_onnx(&bytes).map_err(|e| e.to_string())
    })
    .as_ref()
    .map_err(Clone::clone)
}

/// Trims silence before and after the phrase using embedded Silero VAD.
fn trim_silence(samples: &[f32]) -> Result<Vec<f32>, String> {
    if samples.is_empty() {
        return Ok(Vec::new());
    }
    let vad = load_vad()?;
    let mut state = VadState::new();
    let chunks = samples.len().div_ceil(VAD_CHUNK);
    let mut active = vec![false; chunks];
    let mut buf = [0.0f32; VAD_CHUNK];
    for (i, chunk) in samples.chunks(VAD_CHUNK).enumerate() {
        buf.fill(0.0);
        buf[..chunk.len()].copy_from_slice(chunk);
        let p = vad.chunk(&mut state, &buf);
        active[i] = p >= VAD_THRESHOLD;
    }
    let Some(first) = active.iter().position(|v| *v) else {
        return Ok(Vec::new());
    };
    let last = active.iter().rposition(|v| *v).unwrap_or(first);
    // Keep a small context margin around the detected speech.
    let start = first * VAD_CHUNK;
    let end = ((last + 1) * VAD_CHUNK).min(samples.len());
    let margin = RATE / 5; // 200 ms
    let start = start.saturating_sub(margin);
    let end = (end + margin).min(samples.len());
    Ok(samples[start..end].to_vec())
}

fn load_model() -> Result<&'static Mutex<Option<GigaAMModel>>, String> {
    static ENGINE: OnceLock<Mutex<Option<GigaAMModel>>> = OnceLock::new();
    Ok(ENGINE.get_or_init(|| Mutex::new(None)))
}

fn recognize(samples: &[f32]) -> Result<String, String> {
    let dir = ensure_model()?;
    let engine = load_model()?;
    let mut guard = engine.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        let model = GigaAMModel::load(&dir, &Quantization::Int8)
            .map_err(|e| format!("Не удалось загрузить GigaAM v3: {e}"))?;
        *guard = Some(model);
    }
    let model = guard.as_mut().expect("model loaded above");
    let result = model
        .transcribe_raw(samples, &TranscribeOptions::default())
        .map_err(|e| format!("Ошибка распознавания GigaAM v3: {e}"))?;
    Ok(one_line(&result.text))
}

fn one_line(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}

/// Batch dictation session: accumulate the whole phrase, trim silence with
/// Silero VAD, recognize with GigaAM v3 and return the final text.
pub struct Speech {
    samples: Vec<f32>,
}

impl Speech {
    pub fn new(lang: usize) -> Result<Self, String> {
        if lang >= LANG.len() {
            return Err("Язык не поддерживается".into());
        }
        Ok(Self {
            samples: Vec::with_capacity(RATE * 10),
        })
    }

    pub fn push(&mut self, mono16k: &[f32]) -> &str {
        self.samples.extend_from_slice(mono16k);
        ""
    }

    /// GigaAM v3 runs in batch mode, so there is no incremental preview.
    pub fn snapshot(&self) -> (String, String) {
        (String::new(), String::new())
    }

    pub fn finish(self) -> Result<String, String> {
        let trimmed = trim_silence(&self.samples)?;
        if trimmed.is_empty() {
            return Ok(String::new());
        }
        recognize(&trimmed)
    }
}

/// Band-limited, phase-accurate streaming conversion. The short symmetric FIR
/// has a fixed input delay, even when packets arrive with different lengths.
pub struct Convert {
    rate: u64,
    phase: u64,
    samples: Vec<f32>,
    bank: Vec<[f32; 64]>,
}
impl Convert {
    pub fn new(rate: u32) -> Result<Self, String> {
        if !(8000..=384000).contains(&rate) {
            return Err(format!("Частота {rate} Гц не поддерживается"));
        }
        let cutoff = (RATE as f64 / rate as f64).min(1.0) * 0.93;
        let bank = (0..256)
            .map(|p| {
                let mut taps = [0.0; 64];
                let mut sum = 0.0;
                for (i, tap) in taps.iter_mut().enumerate() {
                    let x = i as f64 - 31.0 - p as f64 / 256.0;
                    let a = std::f64::consts::PI * x;
                    let sinc = if x.abs() < 1e-10 {
                        cutoff
                    } else {
                        (a * cutoff).sin() / a
                    };
                    *tap = (sinc * (0.5 + 0.5 * (a / 32.).cos())) as f32;
                    sum += *tap;
                }
                for t in &mut taps {
                    *t /= sum;
                }
                taps
            })
            .collect();
        Ok(Self {
            rate: rate as u64,
            phase: 0,
            samples: vec![0.; 31],
            bank,
        })
    }
    pub fn push(&mut self, data: &[f32]) -> Vec<f32> {
        if self.rate == RATE as u64 {
            return data.to_vec();
        }
        let unit = RATE as u64;
        self.samples.extend_from_slice(data);
        let mut out = Vec::with_capacity(data.len() * RATE / self.rate as usize + 1);
        while self.phase / unit + 64 <= self.samples.len() as u64 {
            let i = (self.phase / unit) as usize;
            let row = &self.bank[(self.phase % unit * 256 / unit) as usize];
            out.push(
                self.samples[i..i + 64]
                    .iter()
                    .zip(row)
                    .map(|(x, w)| x * w)
                    .sum::<f32>()
                    .clamp(-1., 1.),
            );
            self.phase += self.rate;
        }
        let n = self.phase / unit;
        self.samples.drain(..n as usize);
        self.phase -= n * unit;
        out
    }
    pub fn flush(&mut self) -> Vec<f32> {
        if self.rate == RATE as u64 {
            Vec::new()
        } else {
            self.push(&[0.; 32])
        }
    }
}

pub fn transcribe(data: &[f32], rate: u32, lang: usize) -> Result<String, String> {
    let mut cv = Convert::new(rate)?;
    let mut speech = Speech::new(lang)?;
    for slice in data.chunks(4096) {
        speech.push(&cv.push(slice));
    }
    speech.push(&cv.flush());
    speech.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn silence_and_languages() {
        for i in 0..LANG.len() {
            assert_eq!(transcribe(&vec![0.; RATE], 16000, i).unwrap(), "");
        }
        assert!(Speech::new(3).is_err());
    }
    #[test]
    fn audio_packet_boundaries() {
        for rate in [8000, 16000, 22050, 44100, 48000, 96000, 192000] {
            let data: Vec<f32> = (0..rate).map(|n| (n as f32 * 0.05).cos() * 0.7).collect();
            let mut cv = Convert::new(rate);
            let cv = cv.as_mut().unwrap();
            let mut chunks = Vec::new();
            for s in data.chunks(173) {
                chunks.extend(cv.push(s));
            }
            chunks.extend(cv.flush());
            let mut cv = Convert::new(rate).unwrap();
            let mut whole = cv.push(&data);
            whole.extend(cv.flush());
            assert_eq!(chunks.len(), RATE);
            assert_eq!(whole, chunks);
        }
    }
    #[test]
    fn single_line() {
        assert_eq!(one_line("  Привет!\nКак\tдела?\r\n"), "Привет! Как дела?");
        assert_eq!(one_line("\0тест\u{1b}"), "тест");
    }
}
