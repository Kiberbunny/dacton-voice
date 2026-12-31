//! Native preferences on desktops without an X11 bridge.
//! A short-lived, private Wayland connection owns the window and its seat.
use super::{Any, App, Desktop, Input, prefs};
use std::io::{ErrorKind, Write};
use std::os::fd::AsFd;
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum,
    backend::WaylandError,
    delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_buffer, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm,
        wl_shm_pool, wl_surface,
    },
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

pub(super) struct Window {
    queue: EventQueue<State>,
    state: State,
}
struct State {
    surface: wl_surface::WlSurface,
    top: xdg_toplevel::XdgToplevel,
    shm: wl_shm::WlShm,
    seat: Option<wl_seat::WlSeat>,
    cursor: wl_surface::WlSurface,
    keyboard: bool,
    pointer: bool,
    xy: (f32, f32),
    shift: bool,
    pending: Vec<(Input, f32, f32)>,
    configured: bool,
    redraw: bool,
    height: i32,
    scale: i32,
}
impl State {
    fn push(&mut self, ev: Input) {
        self.pending.push((ev, self.xy.0, self.xy.1));
    }
    fn upload(
        &self,
        q: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        pix: tiny_skia::Pixmap,
    ) -> Any<()> {
        let (w, h) = (pix.width() as i32, pix.height() as i32);
        let mut bytes = pix.take();
        for p in bytes.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        let mut f = tempfile::tempfile()?;
        f.write_all(&bytes)?;
        let pool = self.shm.create_pool(f.as_fd(), bytes.len() as i32, q, ());
        let buffer = pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Argb8888, q, ());
        pool.destroy();
        surface.attach(Some(&buffer), 0, 0);
        surface.damage(0, 0, w, h);
        surface.commit();
        Ok(())
    }
}
impl Window {
    fn create() -> Any<Self> {
        let conn = Connection::connect_to_env()?;
        let (registry, queue) = registry_queue_init::<State>(&conn)?;
        let q = queue.handle();
        let compositor: wl_compositor::WlCompositor = registry.bind(&q, 1..=6, ())?;
        let wm: xdg_wm_base::XdgWmBase = registry.bind(&q, 1..=2, ())?;
        let surface = compositor.create_surface(&q, ());
        let xdg = wm.get_xdg_surface(&surface, &q, ());
        let top = xdg.get_toplevel(&q, ());
        top.set_title("SKVOZA VOICE Clean (GigaAM v3) — Настройки диктовки".into());
        top.set_app_id("skvoza-voice-clean-gigaam".into());
        let state = State {
            shm: registry.bind(&q, 1..=1, ())?,
            seat: registry.bind(&q, 1..=5, ()).ok(),
            surface,
            top,
            cursor: compositor.create_surface(&q, ()),
            configured: false,
            redraw: false,
            height: 0,
            scale: 1,
            keyboard: false,
            pointer: false,
            xy: (0., 0.),
            shift: false,
            pending: Vec::new(),
        };
        let mut arrow = tiny_skia::Pixmap::new(19, 24).unwrap();
        let mut p = tiny_skia::PathBuilder::new();
        p.move_to(1., 1.);
        for (x, y) in [
            (1., 19.),
            (6., 14.),
            (10., 22.),
            (13., 20.),
            (9.5, 13.),
            (16., 13.),
        ] {
            p.line_to(x, y);
        }
        p.close();
        let p = p.finish().unwrap();
        arrow.fill_path(
            &p,
            &super::ui::paint(0x181818),
            tiny_skia::FillRule::Winding,
            Default::default(),
            None,
        );
        arrow.stroke_path(
            &p,
            &super::ui::paint(0xffffff),
            &tiny_skia::Stroke {
                width: 1.3,
                ..Default::default()
            },
            Default::default(),
            None,
        );
        state.upload(&q, &state.cursor, arrow)?;
        state.surface.commit();
        queue.flush()?;
        Ok(Self { queue, state })
    }
}
pub(super) fn process(slot: &mut Option<Window>, app: &mut App, os: &mut Desktop) -> Any<()> {
    if slot.is_none() {
        *slot = Some(Window::create()?);
    }
    let Window { queue, state } = slot.as_mut().unwrap();
    queue.dispatch_pending(state)?;
    if let Some(read) = queue.prepare_read() {
        match read.read() {
            Ok(_) => {
                queue.dispatch_pending(state)?;
            }
            Err(WaylandError::Io(e)) if e.kind() == ErrorKind::WouldBlock => {}
            Err(e) => return Err(e.into()),
        }
    }
    for (event, x, y) in state.pending.drain(..) {
        if let Some(act) = prefs::input(app, event, x, y) {
            app.act(act, os);
        }
    }
    if app.prefs.open && state.configured && (app.dirty || state.redraw || app.prefs.raise) {
        let h = prefs::height(app) as i32;
        if state.height != h {
            state.top.set_min_size(prefs::WIDTH as i32, h);
            state.top.set_max_size(prefs::WIDTH as i32, h);
            state.height = h;
        }
        if state.surface.version() >= 3 {
            state.surface.set_buffer_scale(state.scale);
        }
        state.upload(
            &queue.handle(),
            &state.surface,
            prefs::render(app, state.scale as f32),
        )?;
        state.redraw = false;
        app.prefs.raise = false;
    }
    queue.flush()?;
    Ok(())
}
delegate_noop!(State:ignore wl_compositor::WlCompositor);
delegate_noop!(State:ignore wl_shm::WlShm);
delegate_noop!(State:ignore wl_shm_pool::WlShmPool);
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<wl_buffer::WlBuffer, ()> for State {
    fn event(
        _: &mut Self,
        b: &wl_buffer::WlBuffer,
        e: wl_buffer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = e {
            b.destroy();
        }
    }
}
impl Dispatch<wl_surface::WlSurface, ()> for State {
    fn event(
        s: &mut Self,
        surface: &wl_surface::WlSurface,
        e: wl_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_surface::Event::PreferredBufferScale { factor } = e
            && surface == &s.surface
        {
            s.scale = factor.clamp(1, 4);
            s.redraw = true;
        }
    }
}
impl Dispatch<xdg_wm_base::XdgWmBase, ()> for State {
    fn event(
        _: &mut Self,
        b: &xdg_wm_base::XdgWmBase,
        e: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = e {
            b.pong(serial);
        }
    }
}
impl Dispatch<xdg_surface::XdgSurface, ()> for State {
    fn event(
        s: &mut Self,
        x: &xdg_surface::XdgSurface,
        e: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = e {
            x.ack_configure(serial);
            s.configured = true;
            s.redraw = true;
        }
    }
}
impl Dispatch<xdg_toplevel::XdgToplevel, ()> for State {
    fn event(
        s: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        e: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_toplevel::Event::Close = e {
            s.push(Input::Escape);
        }
    }
}
impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(
        s: &mut Self,
        seat: &wl_seat::WlSeat,
        e: wl_seat::Event,
        _: &(),
        _: &Connection,
        q: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(capabilities),
        } = e
        {
            if capabilities.contains(wl_seat::Capability::Keyboard) && !s.keyboard {
                seat.get_keyboard(q, ());
                s.keyboard = true;
            }
            if capabilities.contains(wl_seat::Capability::Pointer) && !s.pointer {
                seat.get_pointer(q, ());
                s.pointer = true;
            }
        }
    }
}
impl Dispatch<wl_keyboard::WlKeyboard, ()> for State {
    fn event(
        s: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        e: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match e {
            wl_keyboard::Event::Key {
                key,
                state: WEnum::Value(pressed),
                ..
            } => {
                let down = pressed == wl_keyboard::KeyState::Pressed;
                if key == 42 || key == 54 {
                    s.shift = down;
                }
                if down {
                    s.push(match key {
                        1 => Input::Escape,
                        14 => Input::Keys(super::Chord { mods: 0, key: 8 }),
                        2..=10 => Input::Keys(super::Chord {
                            mods: 0,
                            key: (47 + key) as u16,
                        }),
                        11 => Input::Keys(super::Chord { mods: 0, key: 48 }),
                        30 | 48 | 46 | 32 | 18 | 33 => Input::Keys(super::Chord {
                            mods: 0,
                            key: match key {
                                30 => 65,
                                48 => 66,
                                46 => 67,
                                32 => 68,
                                18 => 69,
                                _ => 70,
                            },
                        }),
                        15 if s.shift => Input::Previous,
                        15 => Input::Next,
                        28 | 57 | 96 => Input::Activate,
                        103 | 105 => Input::Left,
                        106 | 108 => Input::Right,
                        _ => return,
                    });
                }
            }
            wl_keyboard::Event::Leave { .. } => {
                s.shift = false;
                s.push(Input::CancelPress);
            }
            _ => {}
        }
    }
}
impl Dispatch<wl_pointer::WlPointer, ()> for State {
    fn event(
        s: &mut Self,
        p: &wl_pointer::WlPointer,
        e: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match e {
            wl_pointer::Event::Enter {
                serial,
                surface_x,
                surface_y,
                ..
            } => {
                p.set_cursor(serial, Some(&s.cursor), 1, 1);
                s.xy = (surface_x as f32, surface_y as f32);
                s.push(Input::Move);
            }
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => {
                s.xy = (surface_x as f32, surface_y as f32);
                s.push(Input::Move);
            }
            wl_pointer::Event::Leave { .. } => s.push(Input::Leave),
            wl_pointer::Event::Button {
                button: 0x110,
                serial,
                state: WEnum::Value(v),
                ..
            } => {
                if v == wl_pointer::ButtonState::Pressed {
                    if prefs::draggable(s.xy.0, s.xy.1)
                        && let Some(seat) = &s.seat
                    {
                        s.top._move(seat, serial);
                    } else {
                        s.push(Input::Down);
                    }
                } else {
                    s.push(Input::Up);
                }
            }
            _ => {}
        }
    }
}
