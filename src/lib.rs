//! Shared speech pipeline for Windows, Linux and macOS.
use flate2::read::GzDecoder;
use std::{
    io::Read,
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};
use tinyasr::{Event, Files, Models, Options, Session, Vad, VadState, Word};

pub const LANG: [&str; 3] = ["ru", "en", "uk"];
pub const RATE: usize = tinyasr::SAMPLE_RATE as usize;
pub const LIMIT: usize = RATE * 300;
const VAD_CHUNK: usize = 512;
const VAD_THRESHOLD: f32 = 0.35;
const VAD_MAX_GAP: usize = 16; // ~512 ms standard Silero VAD pause
const MICRO_GAP: usize = 2; // ~64 ms micro-pause between words
const SOFT_LIMIT: usize = RATE * 60; // cut only after a minute of uninterrupted speech

fn unzip(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut buffer = Vec::new();
    GzDecoder::new(data)
        .read_to_end(&mut buffer)
        .map_err(|e| e.to_string())?;
    Ok(buffer)
}

fn load() -> Result<Models, String> {
    let mut m = Models::load(Files {
        asr: &unzip(include_bytes!("../models/en-ru-uk.tzf.gz"))?,
        vad: &unzip(include_bytes!("../models/silero_vad.onnx.gz"))?,
    })?;
    m.set_threads(std::thread::available_parallelism().map_or(1, |n| n.get().min(4)));
    // A single line is appropriate even in a chat or a terminal. Don't apply paragraph splitting.
    Ok(m)
}

pub fn models() -> Result<&'static Models, String> {
    static MODEL: OnceLock<Result<Models, String>> = OnceLock::new();
    MODEL.get_or_init(load).as_ref().map_err(Clone::clone)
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

fn append(dst: &mut String, words: &[Word]) {
    for word in words {
        if !dst.is_empty() && !word.join {
            dst.push(' ');
        }
        dst.push_str(&word.text);
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}

pub struct Speech {
    session: Session<'static>,
    committed: String,
    preview: String,
}

impl Speech {
    pub fn new(lang: usize) -> Result<Self, String> {
        let start = Instant::now();
        let options = Options {
            clock: Some(Box::new(move || start.elapsed().as_secs_f64())),
            ..Default::default()
        };
        let session = Session::new(
            models()?,
            LANG.get(lang).ok_or("Язык не поддерживается")?,
            options,
        )?;
        Ok(Self {
            session,
            committed: String::new(),
            preview: String::new(),
        })
    }

    fn events(&mut self, events: Vec<Event>) {
        for event in events {
            match event {
                Event::Commit(words) => {
                    append(&mut self.committed, &words);
                    self.preview.clone_from(&self.committed);
                }
                Event::Replace(words) => {
                    self.committed.clear();
                    append(&mut self.committed, &words);
                    self.preview.clone_from(&self.committed);
                }
                Event::Partial { open, tail } => {
                    self.preview.clone_from(&self.committed);
                    append(&mut self.preview, &open);
                    append(&mut self.preview, &tail);
                }
                Event::Eou { .. } => {}
            }
        }
    }

    pub fn push(&mut self, mono16k: &[f32]) -> &str {
        let events = self.session.push(mono16k);
        self.events(events);
        &self.preview
    }

    /// Full text for revisable fields and the immutable prefix for append-only editors.
    pub fn snapshot(&self) -> (String, String) {
        (one_line(&self.preview), one_line(&self.committed))
    }

    pub fn finish(mut self) -> String {
        let events = self.session.finish();
        self.events(events);
        one_line(&self.committed)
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
    Ok(speech.finish())
}

/// Streaming file transcriber for TinyASR. Keeps one Speech instance for the
/// whole file and feeds continuous audio in the engine's native streaming mode.
/// A soft cut is inserted only after a minute of speech without a standard
/// Silero VAD pause, at the first micro-pause between words.
pub struct AudioStream {
    speech: Speech,
    vad: &'static Vad,
    state: VadState,
    buf: [f32; VAD_CHUNK],
    filled: usize,
    gap: usize,
    run: usize,
}

impl AudioStream {
    pub fn new(lang: usize) -> Result<Self, String> {
        let speech = Speech::new(lang)?;
        Ok(Self {
            speech,
            vad: load_vad()?,
            state: VadState::new(),
            buf: [0.0; VAD_CHUNK],
            filled: 0,
            gap: 0,
            run: 0,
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
                self.process(&chunk);
            }
        }
        Ok(())
    }

    fn process(&mut self, chunk: &[f32]) {
        let active = self.vad.chunk(&mut self.state, chunk) >= VAD_THRESHOLD;
        self.speech.push(chunk);
        if active {
            self.gap = 0;
            self.run = self.run.saturating_add(chunk.len());
            return;
        }
        self.gap += 1;
        if self.gap > VAD_MAX_GAP {
            self.run = 0;
        } else {
            self.run = self.run.saturating_add(chunk.len());
            if self.run >= SOFT_LIMIT && self.gap >= MICRO_GAP {
                // Let TinyASR finish the current sentence on this micro-pause
                // without replacing its streaming Session.
                self.speech.push(&vec![0.0; RATE]);
                self.run = 0;
                self.gap = 0;
            }
        }
    }

    pub fn finish(mut self, cancel: &AtomicBool) -> Result<String, String> {
        if cancel.load(Ordering::Relaxed) {
            return Err("Отменено".into());
        }
        if self.filled > 0 {
            let mut chunk = [0.0f32; VAD_CHUNK];
            chunk[..self.filled].copy_from_slice(&self.buf[..self.filled]);
            self.filled = 0;
            self.speech.push(&chunk);
        }
        Ok(self.speech.finish())
    }
}

pub fn transcribe_audio(samples: &[f32], lang: usize) -> Result<String, String> {
    if samples.is_empty() {
        return Ok(String::new());
    }
    let mut stream = AudioStream::new(lang)?;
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
