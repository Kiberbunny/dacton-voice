//! Offline decoding and transcription of audio files.
use dacton_voice::{AudioStream, Convert};
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc::{self, Receiver},
    },
};
use symphonia::core::{
    codecs::audio::{AudioDecoder, AudioDecoderOptions},
    errors::Error,
    formats::{FormatOptions, FormatReader, TrackType, probe::Hint},
    io::{MediaSource, MediaSourceStream},
    meta::MetadataOptions,
};

pub const EXTENSIONS: [&str; 5] = ["wav", "mp3", "ogg", "flac", "m4a"];

pub struct Job {
    pub rx: Receiver<Result<String, String>>,
    pub progress: Arc<AtomicU8>,
    pub cancel: Arc<AtomicBool>,
}

pub fn spawn(path: PathBuf, lang: usize) -> Job {
    let (tx, rx) = mpsc::channel();
    let progress = Arc::new(AtomicU8::new(0));
    let cancel = Arc::new(AtomicBool::new(false));
    let p = progress.clone();
    let c = cancel.clone();
    let _ = std::thread::Builder::new()
        .name("file-transcribe".into())
        .stack_size(12 * 1024 * 1024)
        .spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run(&path, lang, &p, &c)
            }))
            .unwrap_or_else(|_| Err("Не удалось обработать файл".into()));
            let _ = tx.send(result);
        });
    Job {
        rx,
        progress,
        cancel,
    }
}

struct ProgressFile {
    file: File,
    len: u64,
    pos: u64,
    progress: Arc<AtomicU8>,
}

impl ProgressFile {
    fn new(file: File, progress: Arc<AtomicU8>) -> Self {
        let len = file.metadata().map(|m| m.len()).unwrap_or(0);
        Self {
            file,
            len,
            pos: 0,
            progress,
        }
    }
    fn report(&self) {
        if self.len > 0 {
            let pct = (self.pos.min(self.len) as u128 * 99 / self.len as u128) as u8;
            self.progress.fetch_max(pct.min(99), Ordering::Relaxed);
        }
    }
}

impl Read for ProgressFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.file.read(buf)?;
        self.pos += n as u64;
        self.report();
        Ok(n)
    }
}

impl Seek for ProgressFile {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let pos = self.file.seek(from)?;
        self.pos = pos;
        self.report();
        Ok(pos)
    }
}

impl MediaSource for ProgressFile {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.len)
    }
}

fn run(
    path: &Path,
    lang: usize,
    progress: &Arc<AtomicU8>,
    cancel: &Arc<AtomicBool>,
) -> Result<String, String> {
    let mut stream = AudioStream::new(lang)?;
    let mut cv: Option<Convert> = None;
    let mut cv_rate = 0u32;
    decode(path, progress, cancel, |mono, rate| {
        if cv_rate != rate {
            if let Some(old) = cv.as_mut() {
                let tail = old.flush();
                stream.push(&tail, cancel)?;
            }
            cv = Some(Convert::new(rate)?);
            cv_rate = rate;
        }
        let pcm = cv.as_mut().expect("converter initialized").push(mono);
        stream.push(&pcm, cancel)
    })?;
    if let Some(old) = cv.as_mut() {
        let tail = old.flush();
        stream.push(&tail, cancel)?;
    }
    let text = stream.finish(cancel)?;
    progress.store(100, Ordering::Relaxed);
    Ok(text)
}

type Decoder = (u32, Box<dyn AudioDecoder>);

fn make_decoder(format: &dyn FormatReader) -> Result<Option<Decoder>, String> {
    let Some(track) = format.default_track(TrackType::Audio) else {
        return Ok(None);
    };
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or("Аудиопараметры недоступны")?;
    let decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|_| "Кодек не поддерживается".to_string())?;
    Ok(Some((track.id, decoder)))
}

fn decode<F>(
    path: &Path,
    progress: &Arc<AtomicU8>,
    cancel: &Arc<AtomicBool>,
    mut sink: F,
) -> Result<u32, String>
where
    F: FnMut(&[f32], u32) -> Result<(), String>,
{
    let src = File::open(path).map_err(|_| "Не удалось открыть файл".to_string())?;
    let mss = MediaSourceStream::new(
        Box::new(ProgressFile::new(src, progress.clone())),
        Default::default(),
    );
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(&ext.to_ascii_lowercase());
    }
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|_| "Формат файла не поддерживается".to_string())?;
    let Some((mut track_id, mut decoder)) = make_decoder(format.as_ref())? else {
        return Err("В файле нет аудиодорожки".into());
    };
    let mut mono = Vec::new();
    let mut interleaved = Vec::new();
    let mut rate = 0u32;
    let mut any = false;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("Отменено".into());
        }
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(Error::ResetRequired) => {
                match make_decoder(format.as_ref())? {
                    Some((id, d)) => {
                        track_id = id;
                        decoder = d;
                    }
                    None => break,
                }
                continue;
            }
            Err(_) => return Err("Не удалось прочитать аудиофайл".into()),
        };
        if packet.track_id != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            Err(Error::IoError(_)) | Err(Error::DecodeError(_)) => continue,
            Err(Error::ResetRequired) => {
                match make_decoder(format.as_ref())? {
                    Some((id, d)) => {
                        track_id = id;
                        decoder = d;
                    }
                    None => break,
                }
                continue;
            }
            Err(_) => return Err("Не удалось декодировать аудио".into()),
        };
        let spec = decoded.spec();
        let sr = spec.rate();
        if sr == 0 {
            continue;
        }
        let channels = spec.channels().count().max(1);
        interleaved.clear();
        decoded.copy_to_vec_interleaved(&mut interleaved);
        mono.clear();
        mono.reserve(interleaved.len() / channels);
        for frame in interleaved.chunks_exact(channels) {
            mono.push(frame.iter().sum::<f32>() / channels as f32);
        }
        if mono.is_empty() {
            continue;
        }
        rate = sr;
        any = true;
        sink(&mono, sr)?;
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("Отменено".into());
    }
    if !any {
        return Err("Аудиодорожка пуста".into());
    }
    Ok(rate)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decodes_wav_to_mono_and_resamples() {
        let path = std::env::temp_dir().join(format!("dacton-files-{}.wav", std::process::id()));
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(&path, spec).unwrap();
        for _ in 0..800 {
            w.write_sample(0i16).unwrap();
            w.write_sample(0i16).unwrap();
        }
        w.finalize().unwrap();
        let progress = Arc::new(AtomicU8::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let mut samples = Vec::new();
        let rate = decode(&path, &progress, &cancel, |mono, sr| {
            assert_eq!(sr, 8000);
            samples.extend_from_slice(mono);
            Ok(())
        })
        .unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(rate, 8000);
        assert_eq!(samples.len(), 800);
        let mut cv = Convert::new(rate).unwrap();
        let mut pcm = cv.push(&samples);
        pcm.extend(cv.flush());
        assert_eq!(pcm.len(), dacton_voice::RATE / 10);
    }
}
