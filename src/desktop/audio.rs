use dacton_voice::{Convert, LIMIT, RATE, Speech};
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
    mpsc::{self, Receiver, SyncSender, TrySendError},
};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Source {
    pub id: String,
    pub name: String,
}
impl Source {
    fn new(id: String, name: &str) -> Self {
        Self {
            id,
            name: name.split_whitespace().collect::<Vec<_>>().join(" "),
        }
    }
}
pub fn sources() -> Vec<Source> {
    let mut list = vec![Source::new(String::new(), "Системный микрофон")];
    enumerate(&mut list);
    list
}
#[cfg(any(windows, target_os = "macos"))]
fn enumerate(list: &mut Vec<Source>) {
    use cpal::traits::{DeviceTrait, HostTrait};
    let host = cpal::default_host();
    if let Some(device) = host.default_input_device()
        && let Ok(desc) = device.description()
    {
        list[0].name = format!("Системный · {}", desc.name());
    }
    let Ok(devices) = host.input_devices() else {
        return;
    };
    for d in devices {
        if let (Ok(id), Ok(desc)) = (d.id(), d.description()) {
            let id = id.to_string();
            if !list.iter().any(|d| d.id == id) {
                list.push(Source::new(id, desc.name()));
            }
        }
    }
}
#[cfg(target_os = "linux")]
fn enumerate(list: &mut Vec<Source>) {
    use serde_json::Value;
    use std::process::Command;
    // Keep stable names, not transient server indices. Prefer the same backend as capture.
    for (tool, args) in [
        ("pactl", &["-f", "json", "list", "sources"][..]),
        ("pw-dump", &[][..]),
    ] {
        let Ok(result) = Command::new(tool).args(args).output() else {
            continue;
        };
        let Ok(Value::Array(rows)) = serde_json::from_slice(&result.stdout) else {
            continue;
        };
        for r in rows {
            let (backend, id, label) = if tool == "pactl" {
                let Some(name) = r["name"].as_str() else {
                    continue;
                };
                if name.ends_with(".monitor")
                    || r["monitor_of_sink"]
                        .as_str()
                        .is_some_and(|s| s != "n/a" && !s.is_empty())
                {
                    continue;
                }
                ("parec", name, r["description"].as_str())
            } else {
                let p = &r["info"]["props"];
                if p["media.class"] != "Audio/Source" {
                    continue;
                }
                let Some(name) = p["node.name"].as_str() else {
                    continue;
                };
                ("pw-record", name, p["node.description"].as_str())
            };
            list.push(Source::new(format!("{backend}:{id}"), label.unwrap_or(id)));
        }
        if list.len() > 1 {
            return;
        }
    }
    if let Ok(result) = Command::new("arecord").arg("-L").output() {
        for line in String::from_utf8_lossy(&result.stdout).lines() {
            if line.starts_with("plughw:") || line.starts_with("sysdefault:") {
                list.push(Source::new(format!("arecord:{line}"), line));
            }
        }
    }
}
#[test]
#[cfg(any(windows, target_os = "macos"))]
#[ignore = "input device inventory without starting a stream"]
fn resolve_microphones() {
    use cpal::traits::{DeviceTrait, HostTrait};
    let devices = sources();
    assert!(devices[0].id.is_empty());
    let host = cpal::default_host();
    for device in &devices[1..] {
        let id = device.id.parse().unwrap();
        assert!(host.device_by_id(&id).unwrap().supports_input());
        assert!(!device.name.is_empty());
    }
    println!("Available named inputs: {}", devices.len() - 1);
}
pub enum Event {
    Ready,
    CaptureClosed,
    Level(f32),
    Preview(String, String),
    Complete(Result<String, String>),
}
const CUE_MS: u64 = 35;
fn tone(freq: f32, ms: u64, rate: u32) -> Vec<f32> {
    let n = ((rate as u64 * ms) / 1000).max(1) as usize;
    let fade = (rate as f32 * 0.005).max(1.);
    (0..n)
        .map(|i| {
            let edge = (i as f32 / fade).min((n - 1 - i) as f32 / fade).clamp(0., 1.);
            let env = edge * edge * (3. - 2. * edge);
            let phase = std::f32::consts::TAU * freq * i as f32 / rate as f32;
            phase.sin() * env * 0.12
        })
        .collect()
}
#[cfg(target_os = "linux")]
fn tone_pcm(freq: f32, ms: u64, rate: u32) -> Vec<u8> {
    tone(freq, ms, rate)
        .into_iter()
        .flat_map(|v| ((v.clamp(-1., 1.) * 32767.) as i16).to_le_bytes())
        .collect()
}
#[cfg(target_os = "linux")]
fn play_tone(freq: f32, ms: u64) {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let bytes = tone_pcm(freq, ms, 48000);
    let commands: &[(&str, &[&str])] = &[
        ("pw-play", &["--rate=48000", "--channels=1", "--format=s16", "-"]),
        (
            "paplay",
            &["--raw", "--rate=48000", "--channels=1", "--format=s16le"],
        ),
        ("aplay", &["-q", "-t", "raw", "-r", "48000", "-f", "S16_LE", "-c", "1"]),
    ];
    for &(bin, args) in commands {
        let Ok(mut child) = Command::new(bin)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            continue;
        };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(&bytes);
        }
        if child.wait().is_ok_and(|s| s.success()) {
            return;
        }
    }
}
#[cfg(any(windows, target_os = "macos"))]
fn play_tone(freq: f32, ms: u64) {
    use cpal::{
        SampleFormat as F,
        traits::{DeviceTrait, HostTrait, StreamTrait},
    };
    let host = cpal::default_host();
    let Some(device) = host.default_output_device() else {
        return;
    };
    let Ok(config) = device.default_output_config() else {
        return;
    };
    let rate = config.sample_rate();
    let ch = config.channels() as usize;
    let samples = tone(freq, ms, rate);
    macro_rules! output {
        ($ty:ty) => {{
            use cpal::Sample;
            let mut pos = 0usize;
            device.build_output_stream(
                config.into(),
                move |data: &mut [$ty], _| {
                    for frame in data.chunks_mut(ch) {
                        let v = samples.get(pos).copied().unwrap_or(0.);
                        pos += 1;
                        for s in frame {
                            *s = v.to_sample::<$ty>();
                        }
                    }
                },
                |_| {},
                None,
            )
        }};
    }
    let stream = match config.sample_format() {
        F::I8 => output!(i8),
        F::I16 => output!(i16),
        F::I24 => output!(cpal::I24),
        F::I32 => output!(i32),
        F::U8 => output!(u8),
        F::U16 => output!(u16),
        F::U32 => output!(u32),
        F::F32 => output!(f32),
        F::F64 => output!(f64),
        _ => return,
    };
    if let Ok(stream) = stream {
        let _ = stream.play();
        std::thread::sleep(Duration::from_millis(ms + 80));
    }
}
pub fn cue(start: bool) {
    if cfg!(test) {
        return;
    }
    let freq = if start { 520. } else { 780. };
    let _ = std::thread::Builder::new()
        .name("sound-cue".into())
        .spawn(move || play_tone(freq, CUE_MS));
}
pub struct Recording {
    pub rx: Receiver<Event>,
    stop: Arc<AtomicU8>,
}
impl Recording {
    pub fn spawn(lang: usize, source: String) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicU8::new(0));
        let flag = stop.clone();
        std::thread::Builder::new()
            .name("dictation".into())
            .stack_size(12 * 1024 * 1024)
            .spawn(move || {
                let result = std::panic::catch_unwind(|| listen(lang, &source, &flag, &tx))
                    .unwrap_or_else(|_| Err("Ошибка распознавания".into()));
                let _ = tx.send(Event::Complete(result));
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { rx, stop })
    }
    pub fn finish(&self) {
        self.stop.store(1, Ordering::Release);
    }
}
impl Drop for Recording {
    fn drop(&mut self) {
        self.stop.store(2, Ordering::Release);
    }
}
type Packet = Result<Vec<f32>, String>;
const PACKET_WAIT: Duration = Duration::from_millis(25);
const STOP_TAIL: Duration = Duration::from_millis(120);

fn listen(
    lang: usize,
    source: &str,
    flag: &AtomicU8,
    tx: &mpsc::Sender<Event>,
) -> Result<String, String> {
    if flag.load(Ordering::Acquire) == 2 {
        return Ok(String::new());
    }
    let (send, recv) = mpsc::sync_channel::<Packet>(256);
    let broken = Arc::new(AtomicU8::new(0));
    #[cfg(target_os = "macos")]
    {
        super::mac::microphone()?;
        if flag.load(Ordering::Acquire) == 2 {
            return Ok(String::new());
        }
    }
    #[cfg(not(test))]
    let (stream, rate) = open(source, send, broken.clone())?;
    #[cfg(test)]
    let (stream, rate): (Box<dyn std::any::Any>, u32) =
        if let Ok(path) = std::env::var("GOVORI_TEST_WAV") {
            let mut wav = hound::WavReader::open(path).unwrap();
            let rate = wav.spec().sample_rate;
            let channels = wav.spec().channels as usize;
            let samples: Vec<_> = wav
                .samples::<i16>()
                .map(|n| n.unwrap() as f32 / 32768.)
                .collect();
            let mono: Vec<_> = samples
                .chunks_exact(channels)
                .map(|p| p.iter().sum::<f32>() / channels as f32)
                .collect();
            for p in mono.chunks((rate / 20) as usize) {
                deliver(&send, &broken, p.to_vec());
            }
            (Box::new(send), rate)
        } else {
            let (s, r) = open(source, send, broken.clone())?;
            (Box::new(s), r)
        };
    let mut cv = Convert::new(rate)?;
    let _ = tx.send(Event::Ready);
    let mut speech = Speech::new(lang)?;
    let mut last_packet = Instant::now();
    let mut previous = (String::new(), String::new());
    let mut n = 0;
    let mut buf = Vec::new();
    let deadline = loop {
        match flag.load(Ordering::Acquire) {
            2 => return Ok(String::new()),
            1 => break Some(Instant::now() + STOP_TAIL),
            _ => {}
        }
        if broken.load(Ordering::Relaxed) != 0 {
            return Err("Потерян сигнал с микрофона".into());
        }
        match recv.recv_timeout(PACKET_WAIT) {
            Ok(chunk) => {
                buf.extend(cv.push(&chunk?));
                last_packet = Instant::now();
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err("Микрофон отключён".into()),
            Err(_) if last_packet.elapsed() > Duration::from_secs(5) => {
                return Err("Нет данных с микрофона".into());
            }
            Err(_) => continue,
        }
        if buf.len() < RATE / 25 {
            continue;
        }
        n += buf.len();
        let rms = (buf.iter().map(|x| x * x).sum::<f32>() / (buf.len() as f32)).sqrt();
        // Send the level independently of transcript changes and before inference.
        let _ = tx.send(Event::Level(rms));
        speech.push(&buf);
        let snap = speech.snapshot();
        if snap != previous {
            previous = snap.clone();
            let _ = tx.send(Event::Preview(snap.0, snap.1));
        }
        buf.clear();
        if n >= LIMIT {
            break None;
        }
    };
    // Keep receiving without running live inference inside the Stop window.
    if let Some(deadline) = deadline {
        receive_tail(&recv, flag, deadline, |chunk| buf.extend(cv.push(&chunk)))?;
    }
    drop(stream);
    if flag.load(Ordering::Acquire) == 2 {
        return Ok(String::new());
    }
    let _ = tx.send(Event::CaptureClosed);
    // Finish packets already queued. A disconnect after shutdown is expected.
    for packet in recv.try_iter() {
        if flag.load(Ordering::Acquire) == 2 {
            return Ok(String::new());
        }
        buf.extend(cv.push(&packet?));
    }
    if broken.load(Ordering::Relaxed) != 0 {
        return Err("Потерян сигнал с микрофона".into());
    }
    buf.extend(cv.flush());
    if flag.load(Ordering::Acquire) == 2 {
        return Ok(String::new());
    }
    if !buf.is_empty() {
        speech.push(&buf);
    }
    Ok(speech.finish())
}

fn receive_tail(
    recv: &Receiver<Packet>,
    flag: &AtomicU8,
    deadline: Instant,
    mut accept: impl FnMut(Vec<f32>),
) -> Result<(), String> {
    while flag.load(Ordering::Acquire) != 2 {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        match recv.recv_timeout(remaining.min(PACKET_WAIT)) {
            Ok(packet) if flag.load(Ordering::Acquire) != 2 => accept(packet?),
            Ok(_) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
    Ok(())
}

fn deliver(send: &SyncSender<Packet>, broken: &AtomicU8, samples: Vec<f32>) {
    if let Err(TrySendError::Full(_)) = send.try_send(Ok(samples)) {
        broken.store(1, Ordering::Relaxed);
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn open(
    source: &str,
    send: SyncSender<Packet>,
    broken: Arc<AtomicU8>,
) -> Result<(cpal::Stream, u32), String> {
    use cpal::{
        SampleFormat as F,
        traits::{DeviceTrait, HostTrait, StreamTrait},
    };
    let host = cpal::default_host();
    let device = if source.is_empty() {
        host.default_input_device().ok_or("Микрофон не найден")?
    } else {
        let id = source.parse().map_err(|_| "Выберите микрофон заново")?;
        host.device_by_id(&id)
            .filter(|d| d.supports_input())
            .ok_or("Выбранный микрофон отключён")?
    };
    let config = device
        .default_input_config()
        .map_err(|_| "Микрофон недоступен")?;
    let rate = config.sample_rate();
    let ch = config.channels() as usize;
    let err = broken.clone();
    let on_error = move |e: cpal::Error| {
        if !matches!(
            e.kind(),
            cpal::ErrorKind::RealtimeDenied | cpal::ErrorKind::Xrun
        ) {
            err.store(1, Ordering::Relaxed);
        }
    };
    macro_rules! input {
        ($ty:ty) => {
            device.build_input_stream(
                config.into(),
                move |data: &[$ty], _| {
                    let mono = data
                        .chunks_exact(ch)
                        .map(|frame| {
                            use cpal::Sample;
                            (frame.iter().map(|v| v.to_sample::<f32>()).sum::<f32>() / ch as f32)
                                .clamp(-1., 1.)
                        })
                        .collect();
                    deliver(&send, &broken, mono);
                },
                on_error,
                None,
            )
        };
    }
    let stream = match config.sample_format() {
        F::I8 => input!(i8),
        F::I16 => input!(i16),
        F::I24 => input!(cpal::I24),
        F::I32 => input!(i32),
        F::U8 => input!(u8),
        F::U16 => input!(u16),
        F::U32 => input!(u32),
        F::F32 => input!(f32),
        F::F64 => input!(f64),
        _ => return Err("Неподдерживаемый формат звука".into()),
    }
    .map_err(|_| "Проверьте доступ к микрофону")?;
    stream.play().map_err(|_| "Не удалось начать запись")?;
    Ok((stream, rate))
}

#[cfg(target_os = "linux")]
struct AudioPipe(std::process::Child, Option<std::thread::JoinHandle<()>>);
#[cfg(target_os = "linux")]
impl Drop for AudioPipe {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        if let Some(reader) = self.1.take() {
            let _ = reader.join();
        }
    }
}

#[cfg(target_os = "linux")]
fn open(
    source: &str,
    send: SyncSender<Packet>,
    broken: Arc<AtomicU8>,
) -> Result<(AudioPipe, u32), String> {
    use std::{
        io::Read,
        process::{Command, Stdio},
    };
    // Use the system audio server's converter, without shipping a second copy of ALSA.
    let commands: &[(&str, &[&str])] = &[
        (
            "parec",
            &[
                "--raw",
                "--channels=1",
                "--format=s16le",
                "--rate=16000",
                "--latency-msec=40",
            ],
        ),
        (
            "pw-record",
            &["--rate=16000", "--channels=1", "--format=s16", "-"],
        ),
        (
            "arecord",
            &["-q", "-t", "raw", "-r", "16000", "-f", "S16_LE", "-c", "1"],
        ),
    ];
    for &(bin, args) in commands {
        let mut command = Command::new(bin);
        if !source.is_empty() {
            let Some((backend, id)) = source.split_once(':') else {
                continue;
            };
            if backend != bin {
                continue;
            }
            match bin {
                "parec" => {
                    command.arg(format!("--device={id}"));
                }
                "pw-record" => {
                    command.arg(format!("--target={id}"));
                }
                "arecord" => {
                    command.args(["-D", id]);
                }
                _ => continue,
            }
        }
        let Ok(child) = command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
        else {
            continue;
        };
        let mut stream = AudioPipe(child, None);
        std::thread::sleep(Duration::from_millis(70));
        if !matches!(stream.0.try_wait(), Ok(None)) {
            continue;
        }
        let mut out = stream.0.stdout.take().unwrap();
        stream.1 = Some(std::thread::spawn(move || {
            use std::io::ErrorKind;
            let mut buf = [0u8; 1280];
            let mut filled = 0;
            loop {
                let done = match out.read(&mut buf[filled..]) {
                    Ok(0) => true,
                    Ok(n) => {
                        filled += n;
                        false
                    }
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(_) => true,
                };
                if !done && filled < buf.len() {
                    continue;
                }
                let samples: Vec<_> = buf[..filled]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|x| i16::from_le_bytes([x[0], x[1]]) as f32 / 32768.)
                    .collect();
                if !samples.is_empty() {
                    deliver(&send, &broken, samples);
                }
                if done {
                    break;
                }
                filled = 0;
            }
        }));
        return Ok((stream, RATE as u32));
    }
    Err(if source.is_empty() {
        "Нужен parec, pw-record или arecord"
    } else {
        "Выбранный микрофон недоступен"
    }
    .into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stop_accepts_queued_tail_but_cancel_and_expiration_do_not() {
        let (tx, rx) = mpsc::channel();
        tx.send(Ok(vec![0.5])).unwrap();
        drop(tx);
        let flag = AtomicU8::new(2);
        receive_tail(&rx, &flag, Instant::now() + STOP_TAIL, |_| {
            panic!("cancel accepted a packet")
        })
        .unwrap();
        flag.store(1, Ordering::Release);
        receive_tail(&rx, &flag, Instant::now(), |_| {
            panic!("expired deadline accepted a packet")
        })
        .unwrap();
        let mut samples = Vec::new();
        receive_tail(&rx, &flag, Instant::now() + STOP_TAIL, |chunk| {
            samples.extend(chunk);
        })
        .unwrap();
        assert_eq!(samples, [0.5]);
    }
    #[test]
    fn overflow_is_reported() {
        let (tx, _rx) = mpsc::sync_channel(1);
        let b = AtomicU8::new(0);
        deliver(&tx, &b, vec![0.]);
        deliver(&tx, &b, vec![1.]);
        assert_eq!(b.load(Ordering::Relaxed), 1);
    }
    #[test]
    fn cue_is_short_quiet_and_faded() {
        let s = tone(520., CUE_MS, 48000);
        assert_eq!(s.len(), 1680);
        assert!(s.iter().all(|v| v.abs() <= 0.121));
        assert!(s[0].abs() < 0.001 && s[s.len() - 1].abs() < 0.001);
        assert!(s.iter().any(|v| v.abs() > 0.05));
    }
}
