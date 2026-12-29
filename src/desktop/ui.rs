//! Compact non-activating recording strip. All movement is driven by monotonic
//! time. The waveform represents measured microphone energy, including silence.
use super::{
    Action, App, Mode,
    preferences::{Art, PAPER},
};
use std::time::Instant;
use tiny_skia::{Color, FillRule, LineCap, Paint, PathBuilder, Pixmap, Stroke, Transform};

type Box4 = [f32; 4];
const W: u32 = 184;
const COPY_WIDTH: u32 = 212;
const CLOSE_WIDTH: u32 = 42;
const N: usize = 15;
const STEP: f32 = 0.047;
const FG: u32 = 0xf3f4f5;
const DIM: u32 = 0xa7adb3;
const EDGE: u32 = 0x42474d;
pub fn size(mode: Mode) -> (u32, u32) {
    let w = match mode {
        Mode::Manual => COPY_WIDTH + CLOSE_WIDTH,
        Mode::Notice => 304,
        _ => W,
    };
    (w, 40)
}
pub fn hit(a: &App, x: f32, y: f32) -> Option<Action> {
    let (w, h) = size(a.mode);
    if x < 1. || y < 1. || x >= w as f32 - 1. || y >= h as f32 - 1. {
        return None;
    }
    match a.mode {
        Mode::Manual if x >= COPY_WIDTH as f32 => Some(Action::Hide),
        Mode::Manual => Some(Action::Copy),
        Mode::Notice | Mode::Copied => Some(Action::Hide),
        Mode::Live | Mode::Opening if (18.0..46.).contains(&x) || x >= 153. => Some(Action::Toggle),
        _ => None,
    }
}

pub struct Meter {
    start: Instant,
    last: Instant,
    packet: Instant,
    target: f32,
    pub level: f32,
    history: [f32; N + 1],
    phase: f32,
    elapsed: f32,
}
impl Meter {
    pub fn new(now: Instant) -> Self {
        Self {
            start: now,
            last: now,
            packet: now,
            target: 0.,
            level: 0.,
            history: [0.; N + 1],
            phase: 0.,
            elapsed: 0.,
        }
    }
    #[cfg(all(windows, test))]
    pub fn age(&self) -> f32 {
        self.elapsed
    }
    pub fn sample(&mut self, rms: f32, now: Instant) {
        // Compress the upper range smoothly. A loud syllable still has visible detail.
        let amp = (rms - 0.002).max(0.);
        self.target = amp / (amp + 0.085);
        self.packet = now;
    }
    pub fn advance(&mut self, now: Instant) {
        self.elapsed = now.duration_since(self.start).as_secs_f32();
        let delta = now.duration_since(self.last).as_secs_f32();
        self.last = now;
        if delta > 1. {
            self.history.fill(0.);
            self.level = 0.;
        }
        if now.duration_since(self.packet).as_millis() > 110 {
            self.target = 0.;
        }
        let tau = if self.target > self.level {
            0.024
        } else {
            0.080
        };
        let before = self.level;
        self.level += (self.target - self.level) * (1. - (-delta / tau).exp());
        self.phase += delta.min(1.);
        while self.phase >= STEP {
            self.phase -= STEP;
            self.history.copy_within(1.., 0);
            let f = 1. - self.phase / delta.max(1e-5);
            self.history[N] = before + (self.level - before) * f;
        }
    }
    fn amplitude(&self, i: usize) -> f32 {
        let t = self.phase / STEP;
        self.history[i] + (self.history[i + 1] - self.history[i]) * t
    }
}
pub(super) struct Canvas {
    pub(super) pix: Pixmap,
    pub(super) s: f32,
}
pub(super) fn color(c: u32) -> Color {
    Color::from_rgba8((c >> 16) as u8, (c >> 8) as u8, c as u8, 255)
}
pub(super) fn paint(c: u32) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(color(c));
    p
}

impl Canvas {
    pub(super) fn new(w: u32, h: u32, s: f32) -> Self {
        Self {
            pix: Pixmap::new((w as f32 * s).round() as u32, (h as f32 * s).round() as u32).unwrap(),
            s,
        }
    }
    pub(super) fn rect(&mut self, area: Box4, r: f32, c: u32) {
        let [x, y, w, h] = area;
        let (b, d) = (x + w, y + h);
        let mut p = PathBuilder::new();
        let k = r * 0.447715;
        p.move_to(x + r, y);
        p.line_to(b - r, y);
        p.cubic_to(b - k, y, b, y + k, b, y + r);
        p.line_to(b, d - r);
        p.cubic_to(b, d - k, b - k, d, b - r, d);
        p.line_to(x + r, d);
        p.cubic_to(x + k, d, x, d - k, x, d - r);
        p.line_to(x, y + r);
        p.cubic_to(x, y + k, x + k, y, x + r, y);
        p.close();
        self.pix.fill_path(
            &p.finish().unwrap(),
            &paint(c),
            FillRule::Winding,
            Transform::from_scale(self.s, self.s),
            None,
        );
    }
    pub(super) fn line(&mut self, points: &[(f32, f32)], w: f32, c: u32) {
        let mut p = PathBuilder::new();
        p.move_to(points[0].0, points[0].1);
        for pt in &points[1..] {
            p.line_to(pt.0, pt.1);
        }
        let stroke = Stroke {
            width: w,
            line_cap: LineCap::Round,
            line_join: tiny_skia::LineJoin::Round,
            ..Default::default()
        };
        self.pix.stroke_path(
            &p.finish().unwrap(),
            &paint(c),
            &stroke,
            Transform::from_scale(self.s, self.s),
            None,
        );
    }
}
#[cfg(any(test, target_os = "linux", target_os = "macos"))]
pub fn icon(px: u32, template: bool) -> Pixmap {
    // A terminal prompt leading into three voice levels.
    let mut c = Canvas::new(40, 40, px as f32 / 40.);
    if !template {
        c.rect([0., 0., 40., 40.], 10., 0x687078);
        c.rect([1., 1., 38., 38.], 9., PAPER);
    }
    let ink = if template {
        0
    } else {
        super::preferences::MINT
    };
    let width = if px <= 24 || template { 3.8 } else { 3.1 };
    let pad = if template { 3. } else { 0. };
    c.line(
        &[(8. - pad, 14. - pad), (14., 20.), (8. - pad, 26. + pad)],
        width,
        if template { 0 } else { FG },
    );
    for (x, r) in [(20., 4.), (26. + pad * 0.5, 10. + pad), (32. + pad, 6.)] {
        c.line(&[(x, 20. - r), (x, 20. + r)], width, ink);
    }
    c.pix
}
fn mic(art: &mut Art, c: u32, dy: f32) {
    art.cv.rect([28., 10. + dy, 8., 13.], 4., c);
    art.cv.rect([29.7, 11.7 + dy, 4.6, 9.6], 2.3, PAPER);
    let mut arc = PathBuilder::new();
    arc.move_to(25., 19. + dy);
    arc.cubic_to(25., 28.5 + dy, 39., 28.5 + dy, 39., 19. + dy);
    art.stroke(arc, 1.8, c);
    art.cv.line(&[(32., 26. + dy), (32., 29.5 + dy)], 1.8, c);
}
fn meter_tint(amp: f32, i: usize, accent: u32) -> u32 {
    let f = (amp * 4.).min(1.) * (0.5 + 0.5 * i as f32 / (N - 1) as f32);
    super::preferences::mix(PAPER, accent, 0.50 + 0.50 * f)
}
fn timer(seconds: u32) -> String {
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}
pub fn render(a: &App, s: f32) -> Pixmap {
    let accent = a.tint();
    let (w, h) = size(a.mode);
    let mut art = Art::new(w, h, s);
    if a.mode == Mode::Hidden {
        return art.cv.pix;
    }
    let w = w as f32;
    art.cv.rect([0., 0., w, 40.], 11., EDGE);
    art.cv.rect([1., 1., w - 2., 38.], 10., PAPER);
    let time = a.meter.elapsed;
    let ease = 1. - (-time * 12.).exp();
    if a.mode.active() {
        for x in [9., 13.] {
            for y in [15., 19., 23.] {
                art.cv.rect(
                    [x, y, 2., 2.],
                    1.,
                    if a.drag.is_some() { FG } else { 0x838991 },
                );
            }
        }
        let live = a.mode == Mode::Live;
        let steady = 0.5 + 0.5 * (time * 3.5).sin();
        mic(
            &mut art,
            if live { accent } else { DIM },
            if live { (1. - ease) * 2. } else { 0. },
        );
        if live {
            // A small light breathes inside the microphone even in a quiet room.
            let r = 0.95 + 0.85 * steady;
            art.cv.rect([32. - r, 18.5 - r, 2. * r, 2. * r], r, accent);
            let paused = a.changed_focus && a.live && !a.wayland;
            let (mid, height) = if paused { (11., 5.) } else { (20., 12.5) };
            for i in 0..N {
                let amp = a.meter.amplitude(i);
                let x = 49. + 4. * i as f32;
                let half = 1.125 + (amp * height) * ease;
                art.cv.rect(
                    [x, mid - half, 2.25, 2. * half],
                    1.125,
                    meter_tint(amp, i, accent),
                );
            }
            if paused {
                art.center("Без ввода", [44., 17., 68., 20.], 11.5, 1, FG);
            }
            art.center(&timer(time as u32), [110., 0., 47., 40.], 13.5, 3, FG);
        } else {
            let busy = a.mode == Mode::Busy;
            art.text(
                if busy {
                    "Обработка"
                } else {
                    "Запуск"
                },
                51.,
                20.,
                13.,
                3,
                FG,
            );
            let x = if busy { 135. } else { 109. };
            for i in 0..3 {
                let lift = ((time * 6. - i as f32 * 0.84).sin().max(0.)).powi(2);
                art.cv
                    .rect([x + i as f32 * 6., 22. - lift * 4., 3., 3.], 1.5, accent);
            }
        }
        if a.mode != Mode::Busy {
            if a.hover.is_some() {
                art.cv.rect([155., 7., 25., 26.], 6., 0x39403f);
            }
            art.cv.rect(
                [163., 15., 10., 10.],
                2.3,
                if a.hover.is_some() { accent } else { FG },
            );
        }
    } else {
        let c = if a.hover == Some(Action::Hide) {
            accent
        } else {
            FG
        };
        match a.mode {
            Mode::Manual => {
                let c = if a.hover == Some(Action::Copy) {
                    accent
                } else {
                    FG
                };
                art.cv.rect([14., 11., 12., 14.], 2., c);
                art.cv.rect([15.5, 12.5, 9., 11.], 1., PAPER);
                art.cv.rect([17., 14., 16., 18.], 3., PAPER);
                art.cv.rect([19., 16., 12., 14.], 2., c);
                art.cv.rect([20.5, 17.5, 9., 11.], 1., PAPER);
                art.text("Скопировать диктовку", 44., 20., 14., 1, c);
                let x = COPY_WIDTH as f32 + CLOSE_WIDTH as f32 / 2.;
                art.cv.rect([COPY_WIDTH as f32, 10., 1., 20.], 0., EDGE);
                let close = if a.hover == Some(Action::Hide) {
                    art.cv.rect([x - 14., 6., 28., 28.], 6., 0x35383d);
                    FG
                } else {
                    DIM
                };
                art.cv.line(&[(x - 4.5, 15.5), (x + 4.5, 24.5)], 1.6, close);
                art.cv.line(&[(x - 4.5, 24.5), (x + 4.5, 15.5)], 1.6, close);
            }
            Mode::Copied => {
                art.cv
                    .line(&[(16., 20.), (21., 25.), (30., 15.)], 2., accent);
                art.text("Скопировано", 43., 20., 14., 1, c);
            }
            _ => {
                let mut t = a.status.replace(['\n', '\r'], " ");
                if art.text_width(&t, 13., 1) > w - 50. {
                    while art.text_width(&t, 13., 1) > w - 66. && !t.is_empty() {
                        t.pop();
                    }
                    t.push('…');
                }
                art.text("!", 15., 20., 16., 3, 0xffc28c);
                art.text(&t, 35., 20., 13., 1, c);
            }
        }
    }
    art.cv.pix
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[test]
    fn waveform_decays_in_silence() {
        let clock = Instant::now();
        let mut meter = Meter::new(clock);
        meter.sample(0.9, clock);
        meter.advance(clock + Duration::from_millis(55));
        assert!(meter.level > 0.6 && meter.level < 0.9);
        meter.advance(clock + Duration::from_secs(2));
        assert_eq!(meter.level, 0.);
        assert_eq!(meter.amplitude(7), 0.);
        assert_eq!(timer(69), "01:09");
    }
    #[test]
    fn microphone() {
        let mut a = App::new(&mut super::super::tests::Mock::default());
        assert_eq!(a.mode, Mode::Hidden);
        assert!(hit(&a, 30., 20.).is_none());
        a.mode(Mode::Live);
        assert_eq!(hit(&a, 32., 20.), Some(Action::Toggle));
        assert_eq!(hit(&a, 167., 20.), Some(Action::Toggle));
        assert_eq!(hit(&a, 11., 20.), None);
        for mode in [
            Mode::Live,
            Mode::Busy,
            Mode::Manual,
            Mode::Notice,
            Mode::Copied,
        ] {
            a.mode(mode);
            let surface = render(&a, 1.);
            assert_eq!((surface.width(), surface.height()), size(mode));
            assert_eq!(surface.pixels()[0].alpha(), 0);
        }
        a.mode(Mode::Manual);
        assert_eq!(hit(&a, 20., 20.), Some(Action::Copy));
        assert_eq!(hit(&a, 190., 20.), Some(Action::Copy));
        assert_eq!(hit(&a, 233., 20.), Some(Action::Hide));
        assert_eq!(hit(&a, 255., 20.), None);
        a.press((0, 0), (0, 0), 210., 20., 1.);
        assert_eq!(a.release(213., 20.), None);
        a.press((0, 0), (0, 0), 233., 20., 1.);
        assert_eq!(a.release(233., 20.), Some(Action::Hide));
        let Ok(dir) = std::env::var("GOVORI_PREVIEW") else {
            return;
        };
        let path = std::path::Path::new(&dir);
        a.point(233., 20.);
        render(&a, 2.)
            .save_png(path.join("manual-close.png"))
            .unwrap();
        a.point(90., 20.);
        render(&a, 2.)
            .save_png(path.join("manual-copy.png"))
            .unwrap();
        for px in [16, 20, 24, 32, 40, 48, 64, 128, 256, 512, 1024] {
            icon(px, false)
                .save_png(path.join(format!("app{px}.png")))
                .unwrap();
        }
        icon(36, true).save_png(path.join("template.png")).unwrap();

        for (m, name) in [
            (Mode::Live, "recording"),
            (Mode::Opening, "start"),
            (Mode::Busy, "end"),
            (Mode::Manual, "manual"),
            (Mode::Notice, "notice"),
            (Mode::Copied, "copied"),
        ] {
            a.mode(m);
            a.status = "Речь не распознана".into();
            a.meter.elapsed = 7.8;
            a.meter.history = [
                0.1, 0.22, 0.18, 0.39, 0.81, 0.55, 0.33, 0.12, 0.18, 0.5, 0.65, 0.94, 0.5, 0.32,
                0.2, 0.1,
            ];
            for s in [1, 2, 4] {
                render(&a, s as f32)
                    .save_png(path.join(format!("{name}{s}.png")))
                    .unwrap();
                if m == Mode::Live {
                    a.changed_focus = true;
                    render(&a, s as f32)
                        .save_png(path.join(format!("paused{s}.png")))
                        .unwrap();
                    a.changed_focus = false;
                }
            }
        }
        if let Ok(file) = std::env::var("GOVORI_TEST_WAV") {
            let reader = hound::WavReader::open(file).unwrap();
            let rate = reader.spec().sample_rate as usize * reader.spec().channels as usize;
            let pcm = reader
                .into_samples::<i16>()
                .map(|x| x.unwrap() as f32 / 32768.)
                .collect::<Vec<_>>();
            let frames = path.join("frames");
            std::fs::create_dir_all(&frames).unwrap();
            a.mode(Mode::Live);
            let start = a.meter.start;
            for (i, samples) in pcm.chunks(rate / 60).take(300).enumerate() {
                let now = start + Duration::from_secs_f32(i as f32 / 60.);
                if i % 2 == 0 {
                    let rms =
                        (samples.iter().map(|x| x * x).sum::<f32>() / samples.len() as f32).sqrt();
                    a.meter.sample(rms, now);
                }
                a.meter.advance(now);
                if i % 2 == 0 {
                    render(&a, 2.)
                        .save_png(frames.join(format!("frame{:03}.png", i / 2)))
                        .unwrap();
                }
            }
        }
    }
}
