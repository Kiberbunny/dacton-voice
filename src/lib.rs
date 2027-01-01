//! Shared speech pipeline for Windows, Linux and macOS.
//!
//! Recognition uses the embedded GigaAM v4 (ctc-e2e, int8 ONNX with punctuation)
//! model, unpacked once into the application data directory. The embedded
//! Silero VAD model trims silence before and after each phrase.
use flate2::read::GzDecoder;
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Mutex, MutexGuard, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};
use tinyasr::{Vad, VadState};
use transcribe_rs::{SpeechModel, TranscribeOptions, onnx::Quantization, onnx::gigaam::GigaAMModel};

pub const LANG: &str = "ru+en";
pub const RATE: usize = 16_000;
pub const LIMIT: usize = RATE * 300;
pub const MODEL_FILE: &str = "model.int8.onnx";
pub const VOCAB_FILE: &str = "vocab.txt";
const EMBEDDED_MODEL: &[u8] = include_bytes!("../models/gigaam-v4/model.int8.onnx");
const EMBEDDED_VOCAB: &[u8] = include_bytes!("../models/gigaam-v4/vocab.txt");
const VAD_CHUNK: usize = 512;
const VAD_THRESHOLD: f32 = 0.35;
const VAD_MAX_GAP: usize = 16; // ~512 ms standard Silero VAD pause
const MICRO_GAP: usize = 2; // ~64 ms micro-pause between words
const MARGIN: usize = RATE / 5; // 200 ms context around speech
const SEGMENT_SOFT: usize = RATE * 20; // switch to micro-pause cuts after 20 s
const SEGMENT_MAX: usize = RATE * 30; // hard ceiling for GigaAM segments

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelStatus {
    NotReady,
    Preparing,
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

fn data_models_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(root) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(root).join("Dacton Voice GigaAM").join("models");
        }
        if let Some(root) = std::env::var_os("APPDATA") {
            return PathBuf::from(root).join("Dacton Voice GigaAM").join("models");
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(root) = std::env::var_os("XDG_DATA_HOME") {
            return PathBuf::from(root).join("dacton-voice-gigaam").join("models");
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join(".local/share/dacton-voice-gigaam/models");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join("Library/Application Support/dacton-voice-gigaam/models");
        }
    }
    PathBuf::from("models")
}

fn model_dir() -> PathBuf {
    data_models_dir().join("gigaam-v4")
}

fn file_matches(path: &Path, bytes: &[u8]) -> bool {
    std::fs::metadata(path)
        .map(|meta| meta.is_file() && meta.len() == bytes.len() as u64)
        .unwrap_or(false)
}

fn complete(dir: &Path) -> bool {
    file_matches(&dir.join(MODEL_FILE), EMBEDDED_MODEL)
        && file_matches(&dir.join(VOCAB_FILE), EMBEDDED_VOCAB)
}

/// Current model state for UI notifications.
pub fn model_status() -> ModelStatus {
    let current = status_cell().lock().unwrap_or_else(|e| e.into_inner()).clone();
    match current {
        ModelStatus::NotReady => {
            let dir = model_dir();
            if complete(&dir) {
                ModelStatus::Ready(dir)
            } else {
                ModelStatus::NotReady
            }
        }
        other => other,
    }
}

/// Returns the directory containing the unpacked GigaAM v4 int8 files, if present.
pub fn locate_model_dir() -> Option<PathBuf> {
    let dir = model_dir();
    complete(&dir).then_some(dir)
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

fn write_embedded(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if file_matches(path, bytes) {
        return Ok(());
    }
    let tmp = append_part(path);
    std::fs::write(&tmp, bytes)
        .map_err(|e| format!("не удалось записать {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path)
        .map_err(|e| format!("не удалось переименовать {}: {e}", tmp.display()))?;
    Ok(())
}

/// Unpacks the embedded GigaAM v4 int8 ONNX model + vocabulary once into the
/// application data directory (rewriting files whose size does not match).
pub fn ensure_model() -> Result<PathBuf, String> {
    let _guard = PREPARE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = model_dir();
    if complete(&dir) {
        set_status(ModelStatus::Ready(dir.clone()));
        return Ok(dir);
    }
    set_status(ModelStatus::Preparing);
    let result = (|| {
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("не удалось создать папку моделей {}: {e}", dir.display()))?;
        write_embedded(&dir.join(VOCAB_FILE), EMBEDDED_VOCAB)?;
        write_embedded(&dir.join(MODEL_FILE), EMBEDDED_MODEL)?;
        if complete(&dir) {
            Ok(dir.clone())
        } else {
            Err("Не удалось распаковать модель GigaAM v4".to_string())
        }
    })();
    match result {
        Ok(dir) => {
            set_status(ModelStatus::Ready(dir.clone()));
            Ok(dir)
        }
        Err(e) => {
            set_status(ModelStatus::Failed(e.clone()));
            Err(e)
        }
    }
}

/// Prepares model files and warms the shared inference sessions in the background.
pub fn start_model_prepare() -> bool {
    if PREPARE_STARTED.swap(true, Ordering::AcqRel) {
        return false;
    }
    let spawned = std::thread::Builder::new()
        .name("model-prepare".into())
        .spawn(|| {
            if let Ok(dir) = ensure_model() {
                let _ = load_vad();
                drop(load_model(&dir));
            }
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

fn load_model(dir: &Path) -> Result<MutexGuard<'static, Option<GigaAMModel>>, String> {
    static ENGINE: OnceLock<Mutex<Option<GigaAMModel>>> = OnceLock::new();
    let mut guard = ENGINE
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        let model = GigaAMModel::load(dir, &Quantization::Int8)
            .map_err(|e| format!("Не удалось загрузить GigaAM v4: {e}"))?;
        *guard = Some(model);
    }
    Ok(guard)
}

fn recognize(samples: &[f32]) -> Result<String, String> {
    let dir = ensure_model()?;
    let mut guard = load_model(&dir)?;
    let model = guard.as_mut().expect("model loaded above");
    let result = model
        .transcribe_raw(samples, &TranscribeOptions::default())
        .map_err(|e| format!("Ошибка распознавания GigaAM v4: {e}"))?;
    Ok(one_line(&result.text))
}

fn is_filler(word: &str) -> bool {
    let core = word
        .trim_matches(|c: char| !c.is_alphanumeric() && c != '-')
        .to_lowercase();
    let compact = core.replace('-', "");
    let chars: Vec<char> = compact.chars().collect();
    if chars.is_empty() {
        return false;
    }
    chars.iter().all(|&c| c == 'э')
        || (chars.len() >= 2 && chars.iter().all(|&c| c == 'м'))
        || (chars[0] == 'э' && chars[1..].iter().all(|&c| c == 'м'))
        || (chars[0] == 'х' && chars[1..].iter().all(|&c| c == 'м'))
        || matches!(
            compact.as_str(),
            "uh" | "uhh" | "uhhh" | "um" | "umm" | "ummm" | "hmm" | "hm" | "erm" | "er" | "ah" | "eh"
        )
}

fn one_line(text: &str) -> String {
    text.split_whitespace()
        .filter(|word| !is_filler(word))
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}

fn append_segment(out: &mut String, text: &str) {
    if text.is_empty() {
        return;
    }
    let capitalize = out.ends_with(['.', '!', '?']);
    if !out.is_empty() {
        out.push(' ');
    }
    if capitalize
        && let Some((i, letter)) = text.char_indices().find(|(_, c)| c.is_alphabetic())
    {
        out.push_str(&text[..i]);
        out.extend(letter.to_uppercase());
        out.push_str(&text[i + letter.len_utf8()..]);
    } else {
        out.push_str(text);
    }
}

fn chat_punctuation(c: char) -> bool {
    matches!(c, ',' | '.' | '!' | '?' | ';' | ':' | '…')
}

fn is_cyrillic(c: char) -> bool {
    matches!(c, '\u{0400}'..='\u{04FF}')
}

fn latin_to_cyrillic(c: char) -> Option<char> {
    Some(match c {
        'a' => 'а',
        'A' => 'А',
        'c' => 'с',
        'C' => 'С',
        'e' => 'е',
        'E' => 'Е',
        'i' => 'и',
        'I' => 'І',
        'k' => 'к',
        'K' => 'К',
        'm' => 'м',
        'M' => 'М',
        'o' => 'о',
        'O' => 'О',
        'p' => 'р',
        'P' => 'Р',
        't' => 'т',
        'T' => 'Т',
        'x' => 'х',
        'X' => 'Х',
        'y' => 'у',
        'Y' => 'У',
        _ => return None,
    })
}

fn cyrillic_to_latin(c: char) -> Option<char> {
    Some(match c {
        'а' => 'a',
        'А' => 'A',
        'с' => 'c',
        'С' => 'C',
        'е' => 'e',
        'Е' => 'E',
        'и' | 'і' => 'i',
        'И' | 'І' => 'I',
        'к' => 'k',
        'К' => 'K',
        'м' => 'm',
        'М' => 'M',
        'о' => 'o',
        'О' => 'O',
        'р' => 'p',
        'Р' => 'P',
        'т' => 't',
        'Т' => 'T',
        'х' => 'x',
        'Х' => 'X',
        'у' => 'y',
        'У' => 'Y',
        _ => return None,
    })
}

/// Fixes mixed Latin/Cyrillic words produced by speech recognition.
/// The majority script wins; a tie is resolved in favor of Cyrillic.
pub fn fix_mixed_script(text: &str) -> String {
    fn flush(word: &mut String, out: &mut String) {
        if word.is_empty() {
            return;
        }
        let cyrillic = word.chars().filter(|c| is_cyrillic(*c)).count();
        let latin = word.chars().filter(|c| c.is_ascii_alphabetic()).count();
        if cyrillic == 0 || latin == 0 {
            out.push_str(word);
        } else if cyrillic >= latin {
            out.extend(word.chars().map(|c| latin_to_cyrillic(c).unwrap_or(c)));
        } else {
            out.extend(word.chars().map(|c| cyrillic_to_latin(c).unwrap_or(c)));
        }
        word.clear();
    }

    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    for c in text.chars() {
        if c.is_whitespace() {
            flush(&mut word, &mut out);
            out.push(c);
        } else {
            word.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// Makes dictated text friendlier for chat inputs: replaces typographic
/// dashes with commas and drops a single final period, keeping `?`, `!` and `...`.
pub fn chat_style(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        if matches!(chars[i], '—' | '–') {
            while out.ends_with(' ') {
                out.pop();
            }
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            let prev = out.chars().last();
            let next = chars.get(j).copied();
            match (prev, next) {
                (Some(p), Some(n)) if chat_punctuation(p) => {
                    if !chat_punctuation(n) {
                        out.push(' ');
                    }
                }
                (Some(_), Some(n)) if chat_punctuation(n) => {}
                (Some(_), Some(_)) => out.push_str(", "),
                _ => {}
            }
            i = j;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    let mut clean = String::with_capacity(out.len());
    for c in out.chars() {
        if c.is_whitespace() {
            if !clean.is_empty() && !clean.ends_with(' ') {
                clean.push(' ');
            }
        } else {
            clean.push(c);
        }
    }
    let mut clean = clean.trim().to_string();
    if clean.ends_with('.') && !clean.ends_with("..") {
        clean.pop();
        while clean.ends_with(' ') {
            clean.pop();
        }
    }
    clean
}

/// Batch dictation session: accumulate the whole phrase, trim silence with
/// Silero VAD, recognize with GigaAM v4 and return the final text.
pub struct Speech {
    samples: Vec<f32>,
}

impl Speech {
    pub fn new(_lang: usize) -> Result<Self, String> {
        Ok(Self {
            samples: Vec::with_capacity(RATE * 10),
        })
    }

    pub fn push(&mut self, mono16k: &[f32]) -> &str {
        self.samples.extend_from_slice(mono16k);
        ""
    }

    /// GigaAM v4 runs in batch mode, so there is no incremental preview.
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

pub fn transcribe(data: &[f32], rate: u32, _lang: usize) -> Result<String, String> {
    let mut cv = Convert::new(rate)?;
    let mut speech = Speech::new(0)?;
    for slice in data.chunks(4096) {
        speech.push(&cv.push(slice));
    }
    speech.push(&cv.flush());
    speech.finish()
}

/// Streaming file transcriber: feeds 16 kHz mono samples through Silero VAD
/// and recognizes bounded GigaAM segments as soon as they close.
pub struct AudioStream {
    vad: &'static Vad,
    state: VadState,
    buf: [f32; VAD_CHUNK],
    filled: usize,
    pre_roll: Vec<f32>,
    segment: Vec<f32>,
    active_start: usize,
    last_active_end: usize,
    gap: usize,
    out: String,
}

impl AudioStream {
    pub fn new(_lang: usize) -> Result<Self, String> {
        Ok(Self {
            vad: load_vad()?,
            state: VadState::new(),
            buf: [0.0; VAD_CHUNK],
            filled: 0,
            pre_roll: Vec::with_capacity(MARGIN + VAD_CHUNK),
            segment: Vec::with_capacity(SEGMENT_MAX + MARGIN + VAD_CHUNK),
            active_start: 0,
            last_active_end: 0,
            gap: 0,
            out: String::new(),
        })
    }

    pub fn push(&mut self, mono16k: &[f32], cancel: &AtomicBool) -> Result<(), String> {
        for &sample in mono16k {
            if cancel.load(Ordering::Relaxed) {
                return Err("Отменено".into());
            }
            self.buf[self.filled] = sample;
            self.filled += 1;
            if self.filled == VAD_CHUNK {
                self.filled = 0;
                let chunk = self.buf;
                self.process(&chunk, cancel)?;
            }
        }
        Ok(())
    }

    fn process(&mut self, chunk: &[f32], cancel: &AtomicBool) -> Result<(), String> {
        if cancel.load(Ordering::Relaxed) {
            return Err("Отменено".into());
        }
        let active = self.vad.chunk(&mut self.state, chunk) >= VAD_THRESHOLD;

        if !self.segment.is_empty() && self.segment.len() + chunk.len() > SEGMENT_MAX {
            let tail = self.segment[self.segment.len().saturating_sub(MARGIN)..].to_vec();
            self.flush_segment(cancel)?;
            self.pre_roll = tail;
        }

        if self.segment.is_empty() {
            if active {
                self.segment.extend_from_slice(&self.pre_roll);
                self.active_start = self.segment.len();
                self.segment.extend_from_slice(chunk);
                self.last_active_end = self.segment.len();
                self.gap = 0;
                self.pre_roll.clear();
            } else {
                self.pre_roll.extend_from_slice(chunk);
                if self.pre_roll.len() > MARGIN {
                    let drop = self.pre_roll.len() - MARGIN;
                    self.pre_roll.drain(..drop);
                }
            }
            return Ok(());
        }

        self.segment.extend_from_slice(chunk);
        if active {
            self.last_active_end = self.segment.len();
            self.gap = 0;
        } else {
            self.gap += 1;
        }
        let speech = self.segment.len() - self.active_start;
        let pause = self.gap > VAD_MAX_GAP;
        let micro = speech >= SEGMENT_SOFT && self.gap >= MICRO_GAP;
        if pause || micro {
            self.flush_segment(cancel)?;
        }
        Ok(())
    }

    fn flush_segment(&mut self, cancel: &AtomicBool) -> Result<(), String> {
        if self.segment.is_empty() {
            return Ok(());
        }
        if cancel.load(Ordering::Relaxed) {
            return Err("Отменено".into());
        }
        let end = (self.last_active_end + MARGIN).min(self.segment.len());
        if end > 0 {
            let text = recognize(&self.segment[..end])?;
            if cancel.load(Ordering::Relaxed) {
                return Err("Отменено".into());
            }
            append_segment(&mut self.out, &text);
        }
        self.segment.clear();
        self.active_start = 0;
        self.last_active_end = 0;
        self.gap = 0;
        Ok(())
    }

    pub fn finish(mut self, cancel: &AtomicBool) -> Result<String, String> {
        if cancel.load(Ordering::Relaxed) {
            return Err("Отменено".into());
        }
        if self.filled > 0 {
            let mut chunk = [0.0f32; VAD_CHUNK];
            chunk[..self.filled].copy_from_slice(&self.buf[..self.filled]);
            self.filled = 0;
            self.process(&chunk, cancel)?;
        }
        self.flush_segment(cancel)?;
        if cancel.load(Ordering::Relaxed) {
            return Err("Отменено".into());
        }
        Ok(one_line(&self.out))
    }
}

pub fn transcribe_audio(samples: &[f32]) -> Result<String, String> {
    if samples.is_empty() {
        return Ok(String::new());
    }
    let mut stream = AudioStream::new(0)?;
    let cancel = AtomicBool::new(false);
    for slice in samples.chunks(4096) {
        stream.push(slice, &cancel)?;
    }
    stream.finish(&cancel)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn silence_and_fixed_russian_language() {
        for i in 0..=3 {
            assert_eq!(transcribe(&vec![0.; RATE], 16000, i).unwrap(), "");
        }
        assert!(Speech::new(3).is_ok());
        assert_eq!(LANG, "ru+en");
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
        assert_eq!(
            one_line("Э-э, привет! Эм, ну вот, um hello hmm."),
            "привет! ну вот, hello"
        );
    }

    #[test]
    fn capitalizes_segment_after_sentence_end() {
        for mark in ['.', '!', '?'] {
            let mut out = format!("Первое предложение{mark}");
            append_segment(&mut out, "«второе» без точки");
            append_segment(&mut out, "продолжается");
            assert_eq!(
                out,
                format!("Первое предложение{mark} «Второе» без точки продолжается")
            );
        }
    }

    #[test]
    fn fix_mixed_script_words() {
        // More Cyrillic letters: Latin lookalikes become Cyrillic.
        assert_eq!(fix_mixed_script("Олаmу"), "Оламу");
        assert_eq!(fix_mixed_script("Привeт, мир!"), "Привет, мир!");
        // More Latin letters: Cyrillic lookalikes become Latin.
        assert_eq!(fix_mixed_script("DeepSиek"), "DeepSiek");
        assert_eq!(fix_mixed_script("Hеllo world"), "Hello world");
        // A tie chooses Cyrillic.
        assert_eq!(fix_mixed_script("aс"), "ас");
        // Pure words and punctuation stay untouched.
        assert_eq!(fix_mixed_script("Привет — мир."), "Привет — мир.");
        assert_eq!(fix_mixed_script("Hello, world!"), "Hello, world!");
        // Uppercase and Ukrainian lookalikes are handled too.
        assert_eq!(fix_mixed_script("Iнтернет"), "Інтернет");
        assert_eq!(fix_mixed_script("HolloІ"), "HolloI");
        assert_eq!(
            fix_mixed_script("Олаmу, DeepSиek!\nНормaльно"),
            "Оламу, DeepSiek!\nНормально"
        );
    }

    #[test]
    fn chat_style_dashes_and_final_period() {
        assert_eq!(chat_style("Привет — мир."), "Привет, мир");
        assert_eq!(chat_style("Привет–мир!"), "Привет, мир!");
        assert_eq!(chat_style("Привет, — как дела?"), "Привет, как дела?");
        assert_eq!(chat_style("Привет — мир..."), "Привет, мир...");
        assert_eq!(chat_style("Привет."), "Привет");
        assert_eq!(chat_style("Привет.."), "Привет..");
        assert_eq!(chat_style("— Привет —"), "Привет");
        assert_eq!(chat_style("Раз — два – три."), "Раз, два, три");
    }

    fn wav_samples(bytes: &[u8]) -> Vec<f32> {
        let wav = hound::WavReader::new(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!(wav.spec().sample_rate, RATE as u32);
        assert_eq!(wav.spec().channels, 1);
        wav.into_samples::<i16>()
            .map(|s| s.unwrap() as f32 / 32768.)
            .collect()
    }

    #[test]
    fn gigaam_v4_loads_and_recognizes_russian_and_english() {
        let dir = ensure_model().unwrap();
        let mut model = GigaAMModel::load(&dir, &Quantization::Int8).unwrap();
        let ru = wav_samples(include_bytes!("../tests/data/ru.wav"));
        let en = wav_samples(include_bytes!("../tests/data/en.wav"));
        let ru_text = one_line(
            &model
                .transcribe_raw(&ru, &TranscribeOptions::default())
                .unwrap()
                .text,
        );
        let en_text = one_line(
            &model
                .transcribe_raw(&en, &TranscribeOptions::default())
                .unwrap()
                .text,
        );
        assert!(
            ru_text.to_lowercase().contains("проверка связи"),
            "Russian text expected, got: {ru_text:?}"
        );
        assert!(
            en_text.to_lowercase().contains("country")
                && en_text.to_lowercase().contains("fellow americans"),
            "English text expected, got: {en_text:?}"
        );
    }
}
