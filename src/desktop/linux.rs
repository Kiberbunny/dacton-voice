//! X11 overlay + passive key grabs. Native Wayland uses a compositor shortcut
//! and wl-copy. It doesn't assume global input injection is available.
use super::{
    Action, App, Chord, Focus, Menu, Mode, System,
    preferences::{self as prefs, Input},
    preset, ui,
};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use x11rb::wrapper::ConnectionExt as _;
mod portal;
mod settings;
mod wayland;
use std::{
    env,
    fs::{self, File},
    io::Write,
    os::unix::{fs::DirBuilderExt, net::UnixDatagram},
    path::PathBuf,
    process::{Command, Stdio},
    sync::Arc,
    time::Duration,
};
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        randr::ConnectionExt as _,
        shape::{ConnectionExt as _, SK, SO},
        xproto::*,
        xtest::ConnectionExt as _,
    },
    rust_connection::RustConnection,
};

type Any<T> = Result<T, Box<dyn std::error::Error>>;
const CONTROL: u32 = 0xffe3;
const ESC: u32 = 0xff1b;

struct X {
    c: RustConnection,
    root: u32,
    window: u32,
    gc: u32,
    depth: u8,
    width: i32,
    height: i32,
    scale: f32,
    key: u8,
    mods: ModMask,
    pressed: u8,
    mouse: (i32, i32),
    previous: Mode,
    last_pin: Option<(i32, i32)>,
    panel: settings::Window,
}
impl X {
    fn new() -> Any<Self> {
        let (c, i) = x11rb::connect(None)?;
        let screen = &c.setup().roots[i];
        let (root, depth) = (screen.root, screen.root_depth);
        let width = screen.width_in_pixels as i32;
        let height = screen.height_in_pixels as i32;
        let window = c.generate_id()?;
        let gc = c.generate_id()?;
        if !matches!(depth, 24 | 32)
            || !c
                .setup()
                .pixmap_formats
                .iter()
                .any(|f| f.depth == depth && f.bits_per_pixel == 32)
        {
            return Err("Нужен 24- или 32-битный экран X11".into());
        }
        let attrs = CreateWindowAux::new().override_redirect(1).event_mask(
            EventMask::EXPOSURE
                | EventMask::BUTTON_PRESS
                | EventMask::BUTTON_RELEASE
                | EventMask::POINTER_MOTION
                | EventMask::LEAVE_WINDOW,
        );
        c.create_window(
            depth,
            window,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_OUTPUT,
            screen.root_visual,
            &attrs,
        )?
        .check()?;
        c.create_gc(gc, window, &CreateGCAux::new())?.check()?;
        let scale = env::var("DACTON_VOICE_SCALE")
            .or_else(|_| env::var("GOVORI_SCALE"))
            .or_else(|_| env::var("GDK_SCALE"))
            .ok()
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(1.)
            .clamp(1., 3.);
        let panel = settings::Window::new(&c, root, screen.root_visual, depth)?;
        Ok(Self {
            panel,
            c,
            root,
            window,
            gc,
            depth,
            width,
            height,
            scale,
            key: 0,
            mods: ModMask::default(),
            pressed: 0,
            mouse: (0, 0),
            previous: Mode::Hidden,
            last_pin: None,
        })
    }

    fn keycode(&self, sym: u32) -> Any<u8> {
        let setup = self.c.setup();
        let first = setup.min_keycode;
        let map = self
            .c
            .get_keyboard_mapping(first, setup.max_keycode - first + 1)?
            .reply()?;
        let k = map
            .keysyms
            .chunks(map.keysyms_per_keycode as usize)
            .position(|syms| syms.contains(&sym))
            .ok_or("Клавиша отсутствует в раскладке")?;
        Ok(first + k as u8)
    }
    fn grab(&self, k: u8, mods: ModMask) -> Any<()> {
        for mask in [
            ModMask::default(),
            ModMask::LOCK,
            ModMask::M2,
            ModMask::LOCK | ModMask::M2,
        ] {
            let item = self.c.grab_key(
                false,
                self.root,
                mods | mask,
                k,
                GrabMode::ASYNC,
                GrabMode::ASYNC,
            )?;
            if let Err(e) = item.check() {
                self.ungrab(k, mods);
                return Err(e.into());
            }
        }
        self.c.flush()?;
        Ok(())
    }
    fn ungrab(&self, k: u8, mods: ModMask) {
        if k != 0 {
            for mask in [
                ModMask::default(),
                ModMask::LOCK,
                ModMask::M2,
                ModMask::LOCK | ModMask::M2,
            ] {
                let _ = self.c.ungrab_key(k, self.root, mods | mask);
            }
            let _ = self.c.flush();
        }
    }
    fn focused(&self) -> Any<u32> {
        Ok(self.c.get_input_focus()?.reply()?.focus)
    }
    fn modifiers(&self) -> Any<bool> {
        let mask = self.c.query_pointer(self.root)?.reply()?.mask;
        Ok(u16::from(mask) & 0x4d != 0)
    }
    fn paste(&self) -> Any<()> {
        let ctrl = self.keycode(CONTROL)?;
        let v = self.keycode('v' as u32)?;
        // A user can assign Ctrl+V as the trigger. Keep our own XTEST paste
        // from starting another recording or consuming the paste.
        let overlap = self.key == v && self.mods == ModMask::CONTROL;
        if overlap {
            self.ungrab(self.key, self.mods);
        }
        let result = (|| -> Any<()> {
            for (t, k) in [
                (KEY_PRESS_EVENT, ctrl),
                (KEY_PRESS_EVENT, v),
                (KEY_RELEASE_EVENT, v),
                (KEY_RELEASE_EVENT, ctrl),
            ] {
                self.c
                    .xtest_fake_input(t, k, x11rb::CURRENT_TIME, 0, 0, 0, 0)?
                    .check()?;
            }
            self.c.flush()?;
            Ok(())
        })();
        if overlap {
            self.grab(self.key, self.mods)?;
        }
        result
    }
    fn events(&mut self, a: &mut App) -> Any<Vec<Action>> {
        self.read_events(a, true)
    }
    fn read_events(&mut self, a: &mut App, check_release: bool) -> Any<Vec<Action>> {
        let mut actions = vec![];
        while let Some(event) = self.c.poll_for_event()? {
            if self.panel.event(&self.c, &event, a, &mut actions)? {
                continue;
            }
            match event {
                Event::Expose(_) => a.dirty = true,
                Event::ButtonPress(p) if p.detail == 1 => {
                    let root = (p.root_x as i32, p.root_y as i32);
                    let origin = (root.0 - p.event_x as i32, root.1 - p.event_y as i32);
                    a.press(
                        origin,
                        root,
                        p.event_x as f32 / self.scale,
                        p.event_y as f32 / self.scale,
                        self.scale,
                    );
                }
                Event::ButtonRelease(p) if p.detail == 1 => {
                    a.motion((p.root_x as i32, p.root_y as i32));
                    if let Some(act) =
                        a.release(p.event_x as f32 / self.scale, p.event_y as f32 / self.scale)
                    {
                        actions.push(act);
                    }
                }
                Event::ButtonPress(p) if p.detail == 3 => actions.push(Action::Cancel),
                Event::MotionNotify(p) => {
                    a.motion((p.root_x as i32, p.root_y as i32));
                    a.point(p.event_x as f32 / self.scale, p.event_y as f32 / self.scale)
                }
                Event::LeaveNotify(_) => a.point(-1., -1.),
                Event::KeyPress(e) if self.pressed != e.detail => {
                    self.pressed = e.detail;
                    if e.detail == self.key && (u16::from(e.state) & 0x4d) == u16::from(self.mods) {
                        actions.push(if a.prefs.capturing() {
                            Action::Key(a.key)
                        } else {
                            Action::Toggle
                        });
                    } else if e.detail == self.keycode(ESC)? {
                        actions.push(Action::Cancel);
                    }
                }
                _ => {}
            }
        }
        if check_release && self.pressed != 0 {
            let map = self.c.query_keymap()?.reply()?.keys;
            if map[(self.pressed / 8) as usize] & (1 << (self.pressed % 8)) == 0 {
                self.pressed = 0;
            }
        }
        Ok(actions)
    }
    fn draw(&mut self, a: &mut App) -> Any<()> {
        self.panel.sync(
            &self.c,
            self.root,
            self.gc,
            self.depth,
            (self.width, self.height),
            self.scale,
            a,
        )?;
        if a.mode == Mode::Hidden {
            self.c.unmap_window(self.window)?;
            self.previous = Mode::Hidden;
            self.c.flush()?;
            return Ok(());
        }
        if self.previous != a.mode && (a.mode == Mode::Opening || self.previous == Mode::Hidden) {
            let p = self.c.query_pointer(self.root)?.reply()?;
            self.mouse = (p.root_x as i32, p.root_y as i32);
        }
        let (mx, my) = a.pinned.unwrap_or(self.mouse);
        let pix = ui::render(a, self.scale);
        let (w, h) = (pix.width() as i32, pix.height() as i32);
        if a.mode != self.previous || self.last_pin != a.pinned {
            self.last_pin = a.pinned;
            let mut r = (0, 0, self.width, self.height);
            if let Ok(cookie) = self.c.randr_get_monitors(self.root, true)
                && let Ok(mon) = cookie.reply()
            {
                for m in mon.monitors {
                    let x = m.x as i32;
                    let y = m.y as i32;
                    if (x..x + m.width as i32).contains(&mx)
                        && (y..y + m.height as i32).contains(&my)
                    {
                        r = (x, y, m.width as i32, m.height as i32);
                        break;
                    }
                }
            }
            let (x, y) = if a.pinned.is_some() {
                (mx, my)
            } else {
                (
                    mx - w / 2,
                    if my - h - 24 < r.1 {
                        my + 30
                    } else {
                        my - h - 24
                    },
                )
            };
            let cfg = ConfigureWindowAux::new()
                .x(x.min(r.0 + r.2 - w).max(r.0))
                .y(y.min(r.1 + r.3 - h).max(r.1))
                .width(w as u32)
                .height(h as u32)
                .stack_mode(StackMode::ABOVE);
            self.c.configure_window(self.window, &cfg)?;
            self.c.map_window(self.window)?;
            self.previous = a.mode;
        }
        // Clip the override-redirect window even without a compositing manager.
        let mut shape = Vec::with_capacity(h as usize);
        for (y, row) in pix.pixels().chunks_exact(w as usize).enumerate() {
            if let (Some(left), Some(right)) = (
                row.iter().position(|p| p.alpha() > 127),
                row.iter().rposition(|p| p.alpha() > 127),
            ) {
                shape.push(Rectangle {
                    x: left as i16,
                    y: y as i16,
                    width: (right - left + 1) as u16,
                    height: 1,
                });
            }
        }
        let _ = self.c.shape_rectangles(
            SO::SET,
            SK::BOUNDING,
            ClipOrdering::UNSORTED,
            self.window,
            0,
            0,
            &shape,
        );
        settings::blit(&self.c, self.window, self.gc, self.depth, pix)
    }
}

struct Desktop {
    x: Option<X>,
    wayland: bool,
    clipboard: Option<arboard::Clipboard>,
}
impl System for Desktop {
    fn has_strip(&self) -> bool {
        self.x.is_some()
    }
    fn wayland(&self) -> bool {
        self.wayland
    }
    fn bind(&mut self, k: Chord) -> bool {
        let Some(x) = self.x.as_mut() else {
            return false;
        };
        let Some(sym) = k.x11() else { return false };
        let Ok(next) = x.keycode(sym) else {
            return false;
        };
        let mut mods = ModMask::default();
        for (bit, flag) in [
            (1, ModMask::M1),
            (2, ModMask::CONTROL),
            (4, ModMask::SHIFT),
            (8, ModMask::M4),
        ] {
            if k.mods & bit != 0 {
                mods |= flag;
            }
        }
        if next == x.key && mods == x.mods {
            return true;
        }
        if x.grab(next, mods).is_err() {
            return false;
        }
        x.ungrab(x.key, x.mods);
        x.key = next;
        x.mods = mods;
        true
    }
    fn escape(&mut self, on: bool) {
        if let Some(x) = &self.x
            && let Ok(k) = x.keycode(ESC)
        {
            if on {
                let _ = x.grab(k, ModMask::default());
            } else {
                x.ungrab(k, ModMask::default());
            }
        }
    }
    fn focus(&self) -> Focus {
        if self.wayland {
            return Focus::default();
        }
        let id = self.x.as_ref().and_then(|x| x.focused().ok()).unwrap_or(0);
        Focus(if id > 1 { id as u64 } else { 0 }, 0)
    }
    fn modifiers(&self) -> bool {
        // A passive XGrabKey stays active until the trigger itself is released,
        // even when Ctrl and Shift are already up. Pasting earlier loses Ctrl+V.
        self.x
            .as_ref()
            .is_some_and(|x| x.pressed != 0 || x.modifiers().unwrap_or(true))
    }
    fn copy(&mut self, text: &str) -> Result<(), &'static str> {
        if self.wayland {
            let mut p = Command::new("wl-copy")
                .args(["--type", "text/plain;charset=utf-8"])
                .stdin(Stdio::piped())
                .spawn()
                .map_err(|_| "Установите wl-clipboard")?;
            p.stdin
                .take()
                .ok_or("Нет доступа к буферу")?
                .write_all(text.as_bytes())
                .map_err(|_| "Ошибка wl-copy")?;
            if p.wait().is_ok_and(|s| s.success()) {
                Ok(())
            } else {
                Err("Ошибка wl-copy")
            }
        } else {
            if self.clipboard.is_none() {
                self.clipboard = arboard::Clipboard::new().ok();
            }
            self.clipboard
                .as_mut()
                .ok_or("Буфер обмена недоступен")?
                .set_text(text)
                .map_err(|_| "Не удалось скопировать")
        }
    }
    fn insert(&mut self, text: &str, preserve_clipboard: bool) -> Result<(), &'static str> {
        use arboard::{Error, SetExtLinux};
        let x = self.x.as_ref().ok_or("Вставьте через Ctrl + V")?;
        let was = self.focus();
        if self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new().ok();
        }
        let clipboard = self.clipboard.as_mut().ok_or("Буфер обмена недоступен")?;
        let previous = if preserve_clipboard {
            const READ_ERROR: &str = "Не удалось сохранить прежний буфер обмена";
            let owner = (|| -> Any<_> {
                let atom = x.c.intern_atom(false, b"CLIPBOARD")?.reply()?.atom;
                Ok(x.c.get_selection_owner(atom)?.reply()?.owner)
            })().map_err(|_| READ_ERROR)?;
            let text = match clipboard.get_text() {
                Ok(text) => Some(text),
                Err(Error::ContentNotAvailable) => None,
                Err(_) => return Err(READ_ERROR),
            };
            let html = match clipboard.get().html() {
                Ok(html) => Some(html),
                Err(Error::ContentNotAvailable) => None,
                Err(_) => return Err(READ_ERROR),
            };
            if owner != 0 && text.is_none() && html.is_none() {
                return Err("Формат прежнего буфера обмена не поддерживается");
            }
            Some((text, html))
        } else {
            None
        };
        clipboard.set().exclude_from_history().text(text).map_err(|_| "Буфер обмена недоступен")?;
        let paste = if x.focused().ok().map(u64::from) == Some(was.0) {
            x.paste().map_err(|_| "Вставьте через Ctrl + V")
        } else {
            Err("Фокус изменился")
        };
        // ponytail: XTEST acknowledges input, not paste completion in the editor.
        // Give asynchronous selection requests time before replacing the payload.
        if paste.is_ok() {
            std::thread::sleep(Duration::from_millis(180));
        }
        if let Some((old_text, html)) = previous
            && clipboard.get_text().ok().as_deref() == Some(text)
        {
            match (old_text, html) {
                (text, Some(html)) => clipboard.set_html(html, text),
                (Some(text), None) => clipboard.set_text(text),
                (None, None) => clipboard.clear(),
            }.map_err(|_| "Не удалось восстановить буфер обмена")?;
        }
        paste
    }
}

fn action(s: &[u8]) -> Option<Action> {
    match s {
        b"--toggle" => Some(Action::Toggle),
        b"--settings" => Some(Action::Settings),
        b"--idle" => Some(Action::Hide),
        b"--live" => Some(Action::Live(true)),
        b"--final" => Some(Action::Live(false)),
        b"--copy" => Some(Action::Copy),
        b"--space" => Some(Action::Key(preset(0))),
        b"--f8" => Some(Action::Key(preset(1))),
        b"--f9" => Some(Action::Key(preset(2))),
        b"--cancel" => Some(Action::Cancel),
        b"--quit" => Some(Action::Quit),
        b"--ru" => Some(Action::Language(0)),
        b"--en" => Some(Action::Language(1)),
        b"--uk" => Some(Action::Language(2)),
        _ => None,
    }
}
fn notify(text: &str) {
    eprintln!("Dacton Voice — {text}");
    let _ = std::thread::spawn({
        let text = text.to_string();
        move || {
            let _ = Command::new("notify-send")
                .args(["-t", "3000", "Dacton Voice", &text])
                .status();
        }
    });
}
struct Socket(PathBuf);
impl Drop for Socket {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[derive(Debug)]
struct Tray {
    rows: Vec<Menu>,
    tx: std::sync::mpsc::Sender<Action>,
    wake: Arc<UnixDatagram>,
}
impl Tray {
    fn send(&self, action: Action) {
        if self.tx.send(action).is_ok() {
            let _ = self.wake.send(&[0]);
        }
    }
}
impl ksni::Tray for Tray {
    const MENU_ON_ACTIVATE: bool = false;
    fn activate(&mut self, _x: i32, _y: i32, _token: Option<String>) {
        self.send(Action::Settings);
    }
    fn id(&self) -> String {
        "dacton-voice".into()
    }
    fn title(&self) -> String {
        "Dacton Voice".into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        [16, 22, 32, 48, 64]
            .into_iter()
            .map(|n| {
                let p = ui::icon(n, false);
                let data = p
                    .pixels()
                    .iter()
                    .flat_map(|p| [p.alpha(), p.red(), p.green(), p.blue()])
                    .collect();
                ksni::Icon {
                    width: n as i32,
                    height: n as i32,
                    data,
                }
            })
            .collect()
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        fn build(rows: &[Menu]) -> Vec<ksni::MenuItem<Tray>> {
            use ksni::menu::{CheckmarkItem, StandardItem, Submenu};
            rows.iter()
                .cloned()
                .map(|r| match r {
                    Menu::Rule => ksni::MenuItem::Separator,
                    Menu::Note(label) => StandardItem {
                        label,
                        enabled: false,
                        ..Default::default()
                    }
                    .into(),
                    Menu::Group(label, children) => Submenu {
                        label,
                        submenu: build(&children),
                        ..Default::default()
                    }
                    .into(),
                    Menu::Item(label, act, on) => {
                        let activate = Box::new(move |t: &mut Tray, _: Option<String>| {
                            t.send(act);
                        });
                        if let Some(checked) = on {
                            CheckmarkItem {
                                label,
                                checked,
                                activate,
                                ..Default::default()
                            }
                            .into()
                        } else {
                            StandardItem {
                                label,
                                activate,
                                ..Default::default()
                            }
                            .into()
                        }
                    }
                })
                .collect()
        }
        build(&self.rows)
    }
}

fn main_loop() -> Any<()> {
    let cmd = env::args().nth(1).unwrap_or("--idle".to_string());
    let first = action(cmd.as_bytes())
        .ok_or("dacton-voice [--settings | --toggle | --cancel | --quit | --ru | --en | --uk | --live | --final | --space | --f8 | --f9 | --copy]")?;
    let dir = env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .ok_or("Нужен XDG_RUNTIME_DIR или HOME")?
        .join("dacton-voice");
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(&dir)?;
    let path = dir.join("control.sock");
    let lock = File::create(dir.join("instance.lock"))?;
    if let Err(e) = lock.try_lock() {
        let client = UnixDatagram::unbound()?;
        for _ in 0..15 {
            if client.send_to(cmd.as_bytes(), &path).is_ok() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        return Err(e.into());
    }
    if matches!(first, Action::Quit | Action::Cancel | Action::Copy) {
        return Ok(());
    }
    let _ = fs::remove_file(&path);
    let sock = UnixDatagram::bind(&path)?;
    let _cleanup = Socket(path);
    sock.set_nonblocking(true)?;
    let wayland = match env::var("XDG_SESSION_TYPE").as_deref() {
        Ok("x11") => false,
        Ok("wayland") => true,
        _ => env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty()),
    };
    let x = match X::new() {
        Ok(x) => Some(x),
        Err(_) if wayland => None,
        Err(e) => return Err(e),
    };
    let mut os = Desktop {
        x,
        wayland,
        clipboard: None,
    };
    let mut app = App::new(&mut os);
    app.act(first, &mut os);
    use ksni::blocking::TrayMethods;
    let (tx, rx) = std::sync::mpsc::channel();
    let (wake_rx, wake_tx) = UnixDatagram::pair()?;
    wake_rx.set_nonblocking(true)?;
    wake_tx.set_nonblocking(true)?;
    let wake_tx = Arc::new(wake_tx);
    let mut rows = app.menu();
    let tray = Tray {
        rows: rows.clone(),
        tx,
        wake: wake_tx.clone(),
    }
    .assume_sni_available(true)
    .spawn()
    .map_err(|e| eprintln!("Dacton Voice · трей недоступен ({e})"))
    .ok();
    let mut prev = Mode::Hidden;
    let mut native = None;
    let portal = wayland.then(|| portal::Portal::spawn(wake_tx));
    while !app.quit {
        let mut buf = [0; 32];
        // Clear wakeups before draining the queues. A racing sender either has
        // work in a queue already or leaves a datagram to wake the next poll.
        while wake_rx.recv(&mut buf).is_ok() {}
        while let Ok(n) = sock.recv(&mut buf) {
            if let Some(act) = action(&buf[..n]) {
                if act != Action::Hide {
                    app.act(act, &mut os);
                } else {
                    app.act(Action::Settings, &mut os);
                }
            }
        }
        for a in rx.try_iter() {
            app.act(a, &mut os);
        }
        if let Some(x) = &mut os.x {
            for act in x.events(&mut app)? {
                app.act(act, &mut os);
            }
        }
        // Render after both background device enumeration and portal replies.
        if let Some(p) = &portal {
            p.poll(&mut app, &mut os);
        }
        app.tick(&mut os);
        if os.x.is_none()
            && app.prefs.open
            && let Err(e) = wayland::process(&mut native, &mut app, &mut os)
        {
            eprintln!("Dacton Voice · Wayland — {e}");
            app.prefs.close();
            notify("Не удалось открыть настройки. Язык можно поменять в меню значка.");
        }
        if !app.prefs.open {
            native = None;
        }
        if app.dirty {
            if let Some(t) = &tray {
                let current = app.menu();
                if current != rows {
                    rows = current;
                    t.update(|t| t.rows = rows.clone());
                }
            }
            if let Some(x) = &mut os.x {
                x.draw(&mut app)?;
            } else if prev != app.mode {
                match app.mode {
                    Mode::Live => notify("Идёт запись. Повторите сочетание для завершения"),
                    Mode::Notice | Mode::Manual | Mode::Copied => notify(&app.status),
                    _ => {}
                }
            }
            prev = app.mode;
            app.dirty = false;
        }
        if app.quit {
            break;
        }
        // A synchronous X11 reply (e.g. during redraw) can buffer hotkey
        // events inside x11rb even when its socket is no longer readable.
        if app.idle()
            && let Some(x) = &mut os.x
        {
            let actions = x.read_events(&mut app, false)?;
            if !actions.is_empty() || app.dirty {
                for act in actions {
                    app.act(act, &mut os);
                }
                continue;
            }
        }
        let ms = if app.prefs.open {
            15
        } else if app.idle() && os.x.as_ref().is_some_and(|x| x.pressed != 0) {
            // Key release is checked with QueryKeymap under the passive grab.
            100
        } else if app.idle() {
            500
        } else {
            16
        };
        let mut fds = [
            PollFd::new(&sock, PollFlags::IN),
            PollFd::new(&wake_rx, PollFlags::IN),
            PollFd::new(&sock, PollFlags::IN),
        ];
        let count = if let Some(x) = &os.x {
            fds[2] = PollFd::new(x.c.stream(), PollFlags::IN);
            3
        } else {
            2
        };
        match poll(
            &mut fds[..count],
            Some(&Timespec {
                tv_sec: 0,
                tv_nsec: ms * 1_000_000,
            }),
        ) {
            Ok(_) | Err(rustix::io::Errno::INTR) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}
pub fn run() -> Result<(), String> {
    main_loop().map_err(|e| e.to_string())
}
