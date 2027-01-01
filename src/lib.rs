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
use tinyasr::{Event, Files, Models, Options, Session, Transcription, Word};

pub const LANG: [&str; 3] = ["ru", "en", "uk"];
pub const RATE: usize = tinyasr::SAMPLE_RATE as usize;
pub const LIMIT: usize = RATE * 300;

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
    m.set_threads(std::thread::available_parallelism().map_or(1, |n| n.get()));
    // A single line is appropriate even in a chat or a terminal. Don't apply paragraph splitting.
    Ok(m)
}

pub fn models() -> Result<&'static Models, String> {
    static MODEL: OnceLock<Result<Models, String>> = OnceLock::new();
    MODEL.get_or_init(load).as_ref().map_err(Clone::clone)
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
    let line: String = text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    fix_mixed_script(&line)
}

/// Fixes mixed Latin/Cyrillic words produced by speech recognition.
pub fn fix_mixed_script(text: &str) -> String {
    const IDENTIFIER_MARKS: [char; 4] = ['-', '‐', '‑', '_'];
    const MAP: [char; 26] = [
        'а', 'в', 'с', 'д', 'е', 'ф', 'г', 'н', 'и', 'j', 'к', 'л', 'м',
        'н', 'о', 'р', 'q', 'р', 'с', 'т', 'у', 'в', 'в', 'х', 'у', 'з',
    ];
    let mut out = String::with_capacity(text.len());
    for word in text.split_inclusive(|c: char| !c.is_alphanumeric() && !IDENTIFIER_MARKS.contains(&c)) {
        // ponytail: fix likely single-letter slips; ambiguous plain words would need a lexicon.
        if word.contains(IDENTIFIER_MARKS) || word.chars().any(char::is_numeric)
            || word.chars().filter(|c| c.is_ascii_alphabetic()).take(2).count() != 1
            || word.chars().filter(|&c| c.is_alphabetic() && matches!(c, '\u{0400}'..='\u{04FF}')).take(3).count() < 3
            || !word.chars().any(|c| c.is_lowercase() && matches!(c, '\u{0400}'..='\u{04FF}'))
        {
            out.push_str(word);
        } else {
            out.extend(word.chars().map(|c| {
                if !c.is_ascii_alphabetic() {
                    return c;
                }
                let mapped = MAP[(c.to_ascii_lowercase() as u8 - b'a') as usize];
                if c.is_ascii_uppercase() {
                    mapped.to_uppercase().next().unwrap_or(c)
                } else {
                    mapped
                }
            }));
        }
    }
    out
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

/// File transcriber using TinyASR's full-context decoding and bounded audio window.
pub struct AudioStream {
    tr: Transcription<'static>,
    out: String,
}

impl AudioStream {
    pub fn new(lang: usize) -> Result<Self, String> {
        let one_lang = LANG.get(lang).ok_or("Язык не поддерживается")?;
        Ok(Self {
            tr: Transcription::new(models()?, one_lang, 4)?,
            out: String::new(),
        })
    }

    pub fn push(&mut self, pcm: &[f32], cancel: &AtomicBool) -> Result<(), String> {
        if cancel.load(Ordering::Relaxed) {
            return Err("Отменено".into());
        }
        self.tr.push(pcm);
        self.drain_ready(cancel)
    }

    #[allow(clippy::while_let_on_iterator, reason = "None can mean more audio is needed")]
    fn drain_ready(&mut self, cancel: &AtomicBool) -> Result<(), String> {
        while let Some(words) = self.tr.next() {
            if cancel.load(Ordering::Relaxed) {
                return Err("Отменено".into());
            }
            // TinyASR carries sentence capitalization across pieces.
            append(&mut self.out, &words);
        }
        if cancel.load(Ordering::Relaxed) {
            return Err("Отменено".into());
        }
        Ok(())
    }

    pub fn finish(mut self, cancel: &AtomicBool) -> Result<String, String> {
        if cancel.load(Ordering::Relaxed) {
            return Err("Отменено".into());
        }
        self.tr.finish();
        self.drain_ready(cancel)?;
        Ok(one_line(&self.out))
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
    #[test]
    fn normalizes_mixed_script_in_transcript_output() {
        assert_eq!(
            super::one_line("Dиепсика, Виндоwс!\nDeepSeek Windows aс Dиепсика-тест"),
            "Диепсика, Виндовс! DeepSeek Windows aс Dиепсика-тест"
        );
        let technical = "RISCовый x86совместимый pHметрия XССЗ pН реле_v TCP‑пакет";
        assert_eq!(super::one_line(technical), technical);
    }
    use super::*;
    #[test]
    fn silence_and_languages() {
        for i in 0..LANG.len() {
            assert_eq!(transcribe(&vec![0.; RATE], 16000, i).unwrap(), "");
        }
        assert!(Speech::new(3).is_err());
    }

    #[test]
    fn file_stream_silence_and_cancellation() {
        assert_eq!(transcribe_audio(&vec![0.; RATE + 1], 0).unwrap(), "");
        assert!(AudioStream::new(LANG.len()).is_err());
        let mut stream = AudioStream::new(0).unwrap();
        let cancel = AtomicBool::new(true);
        assert_eq!(stream.push(&[], &cancel).unwrap_err(), "Отменено");
        assert_eq!(stream.finish(&cancel).unwrap_err(), "Отменено");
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
