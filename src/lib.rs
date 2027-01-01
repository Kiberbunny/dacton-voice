//! Shared speech pipeline for Windows, Linux and macOS.
use flate2::read::GzDecoder;
use std::{io::Read, sync::OnceLock, time::Instant};
use tinyasr::{Event, Files, Models, Options, Session, Vad, VadState, Word};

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

pub fn transcribe_audio(samples: &[f32], lang: usize) -> Result<String, String> {
    if samples.is_empty() {
        return Ok(String::new());
    }
    let vad = load_vad()?;
    let mut state = VadState::new();
    const CHUNK: usize = 512;
    let mut active = vec![false; samples.len().div_ceil(CHUNK)];
    let mut buf = [0.0f32; CHUNK];
    for (i, part) in samples.chunks(CHUNK).enumerate() {
        buf.fill(0.);
        buf[..part.len()].copy_from_slice(part);
        active[i] = vad.chunk(&mut state, &buf) >= 0.35;
    }
    let mut segments = Vec::new();
    let mut start: Option<usize> = None;
    let mut last_active = 0usize;
    for (i, on) in active.iter().copied().enumerate() {
        if on {
            if start.is_none() {
                start = Some(i);
            }
            last_active = i;
        }
        if let Some(s) = start {
            let paused = !on && i.saturating_sub(last_active) > 16;
            let too_long = (i + 1 - s) * CHUNK > LIMIT;
            if paused || too_long {
                segments.push((s, last_active + 1));
                start = if on { Some(i) } else { None };
                if on {
                    last_active = i;
                }
            }
        }
    }
    if let Some(s) = start {
        segments.push((s, last_active + 1));
    }
    let margin = RATE / 5;
    let mut out = String::new();
    for (s, e) in segments {
        let a = (s * CHUNK).saturating_sub(margin);
        let b = ((e * CHUNK) + margin).min(samples.len());
        let text = transcribe(&samples[a..b], RATE as u32, lang)?;
        if !text.is_empty() {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(&text);
        }
    }
    Ok(one_line(&out))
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
