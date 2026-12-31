//! Managed X11/XWayland preferences window. Only the tiny microphone bypasses the WM.
use super::*;
use tiny_skia::Pixmap;
use x11rb::CURRENT_TIME;

pub(super) fn blit(
    c: &RustConnection,
    window: WindowId,
    gc: u32,
    depth: u8,
    pix: Pixmap,
) -> Any<()> {
    let w = pix.width() as usize;
    let mut data = pix.take();
    for p in data.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
        p[3] = 255;
    }
    // Keep image requests below the minimum standard X11 request limit.
    let stride = w * 4;
    let rows = (60_000 / stride).max(1);
    for (i, slice) in data.chunks(rows * stride).enumerate() {
        c.put_image(
            ImageFormat::Z_PIXMAP,
            window,
            gc,
            w as u16,
            (slice.len() / stride) as u16,
            0,
            (i * rows) as i16,
            0,
            depth,
            slice,
        )?;
    }
    c.flush()?;
    Ok(())
}
type WindowId = u32;
pub(super) struct Window {
    id: u32,
    protocols: u32,
    delete: u32,
    active: u32,
    limits: u32,
    scale: f32,
    shown: bool,
    drag: Option<(i32, i32)>,
    size: (u32, u32),
}
impl Window {
    pub fn new(c: &RustConnection, root: u32, visual: u32, depth: u8) -> Any<Self> {
        let id = c.generate_id()?;
        let attrs = CreateWindowAux::new().event_mask(
            EventMask::EXPOSURE
                | EventMask::BUTTON_PRESS
                | EventMask::BUTTON_RELEASE
                | EventMask::POINTER_MOTION
                | EventMask::LEAVE_WINDOW
                | EventMask::KEY_PRESS
                | EventMask::STRUCTURE_NOTIFY
                | EventMask::FOCUS_CHANGE,
        );
        c.create_window(
            depth,
            id,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_OUTPUT,
            visual,
            &attrs,
        )?
        .check()?;
        let atom = |s: &[u8]| -> Any<u32> { Ok(c.intern_atom(false, s)?.reply()?.atom) };
        let protocols = atom(b"WM_PROTOCOLS")?;
        let delete = atom(b"WM_DELETE_WINDOW")?;
        let active = atom(b"_NET_ACTIVE_WINDOW")?;
        let limits = atom(b"WM_NORMAL_HINTS")?;
        let motif = atom(b"_MOTIF_WM_HINTS")?;
        let utf8 = atom(b"UTF8_STRING")?;
        c.change_property32(PropMode::REPLACE, id, protocols, AtomEnum::ATOM, &[delete])?;
        c.change_property32(PropMode::REPLACE, id, motif, motif, &[2, 0, 0, 0, 0])?;
        c.change_property8(
            PropMode::REPLACE,
            id,
            AtomEnum::WM_CLASS,
            AtomEnum::STRING,
            b"skvoza-voice-clean-gigaam\0SkvozaVoiceGigaAM\0",
        )?;
        c.change_property8(
            PropMode::REPLACE,
            id,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            b"SKVOZA VOICE Clean (GigaAM v3) - Settings",
        )?;
        c.change_property8(
            PropMode::REPLACE,
            id,
            atom(b"_NET_WM_NAME")?,
            utf8,
            "SKVOZA VOICE Clean (GigaAM v3) — Настройки диктовки".as_bytes(),
        )?;
        let mark = ui::icon(48, false);
        let mut icon = vec![48, 48];
        icon.extend(
            mark.pixels()
                .iter()
                .map(|p| u32::from_be_bytes([p.alpha(), p.red(), p.green(), p.blue()])),
        );
        c.change_property32(
            PropMode::REPLACE,
            id,
            atom(b"_NET_WM_ICON")?,
            AtomEnum::CARDINAL,
            &icon,
        )?;
        Ok(Self {
            id,
            protocols,
            delete,
            active,
            limits,
            scale: 1.,
            drag: None,
            shown: false,
            size: (0, 0),
        })
    }
    pub fn event(
        &mut self,
        c: &RustConnection,
        e: &Event,
        a: &mut App,
        actions: &mut Vec<Action>,
    ) -> Any<bool> {
        let s = self.scale;
        let mut input = |event, x: i16, y: i16| {
            if let Some(act) = prefs::input(a, event, x as f32 / s, y as f32 / s) {
                actions.push(act);
            }
        };
        match e {
            Event::ClientMessage(ev) if ev.window == self.id => {
                if ev.type_ == self.protocols && ev.data.as_data32()[0] == self.delete {
                    actions.push(Action::Dismiss);
                }
            }
            Event::Expose(ev) if ev.window == self.id => a.dirty = true,
            Event::MapNotify(ev) if ev.window == self.id => {
                if a.prefs.open {
                    c.set_input_focus(InputFocus::PARENT, self.id, CURRENT_TIME)?;
                }
                a.dirty = true;
            }
            Event::ButtonPress(p) if p.event == self.id => {
                if p.detail == 4 {
                    input(Input::WheelUp, 0, 0);
                }
                if p.detail == 5 {
                    input(Input::WheelDown, 0, 0);
                }
                if p.detail == 1 {
                    if prefs::draggable(p.event_x as f32 / s, p.event_y as f32 / s) {
                        self.drag = Some((p.event_x as i32, p.event_y as i32));
                    } else {
                        input(Input::Down, p.event_x, p.event_y);
                    }
                }
            }
            Event::ButtonRelease(p) if p.event == self.id => {
                if self.drag.take().is_none() && p.detail == 1 {
                    input(Input::Up, p.event_x, p.event_y);
                }
            }
            Event::MotionNotify(p) if p.event == self.id => {
                if let Some((dx, dy)) = self.drag {
                    c.configure_window(
                        self.id,
                        &ConfigureWindowAux::new()
                            .x(p.root_x as i32 - dx)
                            .y(p.root_y as i32 - dy),
                    )?;
                    c.flush()?;
                } else {
                    input(Input::Move, p.event_x, p.event_y);
                }
            }
            Event::LeaveNotify(ev) if ev.event == self.id => input(Input::Leave, 0, 0),
            Event::FocusOut(ev) if ev.event == self.id => input(Input::CancelPress, 0, 0),
            Event::KeyPress(ev) if ev.event == self.id => {
                let syms = c.get_keyboard_mapping(ev.detail, 1)?.reply()?.keysyms;
                if let Some(key) = Chord::from_x11(&syms, u16::from(ev.state)) {
                    input(Input::Keys(key), 0, 0);
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn sync(
        &mut self,
        c: &RustConnection,
        root: u32,
        gc: u32,
        depth: u8,
        screen: (i32, i32),
        scale: f32,
        a: &mut App,
    ) -> Any<()> {
        if !a.prefs.open {
            if self.shown {
                c.unmap_window(self.id)?;
                self.shown = false;
                self.drag = None;
                c.flush()?;
            }
            return Ok(());
        }
        let (sw, sh) = screen;
        self.scale = scale
            .min((sw - 12) as f32 / prefs::WIDTH as f32)
            .min((sh - 12) as f32 / prefs::height(a) as f32)
            .max(0.65);
        let pix = prefs::render(a, self.scale);
        let (w, h) = (pix.width(), pix.height());
        if !self.shown || self.size != (w, h) {
            let mut hints = [0; 18];
            hints[0] = (1 << 4) | (1 << 5);
            hints[5..9].copy_from_slice(&[w, h, w, h]);
            c.change_property32(
                PropMode::REPLACE,
                self.id,
                self.limits,
                AtomEnum::WM_SIZE_HINTS,
                &hints,
            )?;
            let mut cfg = ConfigureWindowAux::new().width(w).height(h);
            if !self.shown {
                let mut pos = ((sw - w as i32) / 2, (sh - h as i32) / 2);
                if let (Ok(monitors), Ok(pointer)) =
                    (c.randr_get_monitors(root, true), c.query_pointer(root))
                    && let (Ok(mons), Ok(pt)) = (monitors.reply(), pointer.reply())
                {
                    for m in mons.monitors {
                        if (m.x as i32..m.x as i32 + m.width as i32).contains(&(pt.root_x as i32))
                            && (m.y as i32..m.y as i32 + m.height as i32)
                                .contains(&(pt.root_y as i32))
                        {
                            pos = (
                                m.x as i32 + (m.width as i32 - w as i32) / 2,
                                m.y as i32 + (m.height as i32 - h as i32) / 2,
                            );
                            break;
                        }
                    }
                }
                cfg = cfg.x(pos.0).y(pos.1);
            }
            c.configure_window(self.id, &cfg)?;
            let r = 12. * self.scale;
            let rects = (0..h)
                .map(|y| {
                    let d = (r - 0.5 - y.min(h - 1 - y) as f32).max(0.);
                    let inset = (r - (r * r - d * d).sqrt()).round() as u16;
                    Rectangle {
                        x: inset as i16,
                        y: y as i16,
                        width: w as u16 - 2 * inset,
                        height: 1,
                    }
                })
                .collect::<Vec<_>>();
            let _ = c.shape_rectangles(
                SO::SET,
                SK::BOUNDING,
                ClipOrdering::UNSORTED,
                self.id,
                0,
                0,
                &rects,
            );
            self.size = (w, h);
        }
        if !self.shown || a.prefs.raise {
            c.map_window(self.id)?;
            c.configure_window(
                self.id,
                &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
            )?;
            let msg = ClientMessageEvent::new(32, self.id, self.active, [1, CURRENT_TIME, 0, 0, 0]);
            c.send_event(
                false,
                root,
                EventMask::SUBSTRUCTURE_NOTIFY | EventMask::SUBSTRUCTURE_REDIRECT,
                msg,
            )?;
            a.prefs.raise = false;
            self.shown = true;
        }
        blit(c, self.id, gc, depth, pix)
    }
}
