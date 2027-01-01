//! Offline decoding and transcription of audio files.
use dacton_voice::{Convert, transcribe_audio};
use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
};
use symphonia::core::{
    codecs::audio::AudioDecoderOptions,
    errors::Error,
    formats::{FormatOptions, TrackType, probe::Hint},
    io::MediaSourceStream,
    meta::MetadataOptions,
};

pub const EXTENSIONS: [&str; 5] = ["wav", "mp3", "ogg", "flac", "m4a"];

pub struct Job {
    pub rx: Receiver<Result<String, String>>,
}

pub fn spawn(path: PathBuf, lang: usize) -> Job {
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("file-transcribe".into())
        .stack_size(12 * 1024 * 1024)
        .spawn(move || {
            let result = std::panic::catch_unwind(|| run(&path, lang))
                .unwrap_or_else(|_| Err("Не удалось обработать файл".into()));
            let _ = tx.send(result);
        });
    Job { rx }
}

fn run(path: &Path, lang: usize) -> Result<String, String> {
    let (samples, rate) = decode(path)?;
    let mut cv = Convert::new(rate)?;
    let mut pcm = cv.push(&samples);
    pcm.extend(cv.flush());
    transcribe_audio(&pcm, lang)
}

pub fn decode(path: &Path) -> Result<(Vec<f32>, u32), String> {
    let src = File::open(path).map_err(|_| "Не удалось открыть файл".to_string())?;
    let mss = MediaSourceStream::new(Box::new(src), Default::default());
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
    let track = format
        .default_track(TrackType::Audio)
        .ok_or("В файле нет аудиодорожки")?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or("Аудиопараметры недоступны")?
        .clone();
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .map_err(|_| "Кодек не поддерживается".to_string())?;
    let mut mono = Vec::new();
    let mut rate = 0u32;
    let mut interleaved = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) | Err(Error::ResetRequired) => break,
            Err(_) => return Err("Не удалось прочитать аудиофайл".into()),
        };
        if packet.track_id != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            Err(Error::IoError(_)) | Err(Error::DecodeError(_)) => continue,
            Err(_) => return Err("Не удалось декодировать аудио".into()),
        };
        let spec = decoded.spec();
        if rate == 0 {
            rate = spec.rate();
        }
        let channels = spec.channels().count().max(1);
        interleaved.clear();
        decoded.copy_to_vec_interleaved(&mut interleaved);
        for frame in interleaved.chunks_exact(channels) {
            mono.push(frame.iter().sum::<f32>() / channels as f32);
        }
    }
    if rate == 0 || mono.is_empty() {
        return Err("Аудиодорожка пуста".into());
    }
    Ok((mono, rate))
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
        let (samples, rate) = decode(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(rate, 8000);
        assert_eq!(samples.len(), 800);
        let mut cv = Convert::new(rate).unwrap();
        let mut pcm = cv.push(&samples);
        pcm.extend(cv.flush());
        assert_eq!(pcm.len(), dacton_voice::RATE / 10);
    }
}
