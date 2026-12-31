//! cargo run --release --example check -- sample.wav ru
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().collect();
    let mut wav = hound::WavReader::open(&args[1])?;
    let spec = wav.spec();
    assert_eq!(spec.bits_per_sample, 16);
    let channels = spec.channels as usize;
    let raw: Vec<_> = wav.samples::<i16>().collect::<Result<_, _>>()?;
    let input: Vec<_> = raw
        .chunks_exact(channels)
        .map(|s| s.iter().map(|v| *v as f32).sum::<f32>() / (32768. * channels as f32))
        .collect();
    let lang = skvoza_voice_clean::LANG
        .iter()
        .position(|l| *l == args[2])
        .ok_or("ru / en / uk")?;
    let t = std::time::Instant::now();
    skvoza_voice_clean::ensure_model()?;
    eprintln!("Loaded in {:?}", t.elapsed());
    let t = std::time::Instant::now();
    let text = skvoza_voice_clean::transcribe(&input, spec.sample_rate, lang)?;
    eprintln!(
        "{:.2}s audio decoded in {:?}",
        input.len() as f32 / spec.sample_rate as f32,
        t.elapsed()
    );
    println!("{text}");
    Ok(())
}
