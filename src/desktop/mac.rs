//! AppKit accessory with a non-activating NSPanel and a menu bar item.
use super::{Action, App, Chord, Focus, InputMode, Menu, Mode, System, ui};
use block2::RcBlock;
use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey},
};
use objc2::{
    AnyThread, MainThreadOnly, class, define_class, msg_send,
    rc::{Retained, autoreleasepool},
    runtime::Bool,
    sel,
};
use objc2_app_kit::*;
use objc2_foundation::{
    MainThreadMarker, NSData, NSPoint, NSRect, NSSize, NSString, NSTimer, ns_string,
};
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    ptr::{NonNull, null},
};

mod field;
mod settings;
type Obj = *const c_void;
#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXUIElementCreateApplication(pid: i32) -> Obj;
    fn AXUIElementCopyAttributeValue(element: Obj, key: &NSString, result: *mut Obj) -> i32;
    fn AXUIElementSetMessagingTimeout(element: Obj, timeout: f32) -> i32;
}
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventCreateKeyboardEvent(src: Obj, key: u16, down: bool) -> Obj;
    fn CGEventSetFlags(event: Obj, flags: u64);
    fn CGEventKeyboardSetUnicodeString(event: Obj, len: usize, text: *const u16);
    fn CGEventPostToPid(pid: i32, event: Obj);
    fn CGEventSourceFlagsState(state: i32) -> u64;
    fn CGRequestPostEventAccess() -> bool;
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFHash(obj: Obj) -> usize;
    fn CFRelease(obj: Obj);
}
#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {
    static AVMediaTypeAudio: &'static NSString;
}

// Called on the recording thread, only in response to a user gesture.
pub(super) fn microphone() -> Result<(), String> {
    autoreleasepool(|_| unsafe {
        let status: isize =
            msg_send![class!(AVCaptureDevice),authorizationStatusForMediaType: AVMediaTypeAudio];
        if status == 3 {
            return Ok(());
        }
        if status == 0 {
            let (tx, rx) = std::sync::mpsc::channel();
            let block = RcBlock::new(move |allowed: Bool| {
                let _ = tx.send(allowed.as_bool());
            });
            let _: () = msg_send![class!(AVCaptureDevice),requestAccessForMediaType: AVMediaTypeAudio, completionHandler: &*block];
            if rx
                .recv_timeout(std::time::Duration::from_secs(60))
                .unwrap_or(false)
            {
                return Ok(());
            }
        }
        Err("Разрешите микрофон в настройках macOS".into())
    })
}

thread_local! {
    static TRAY_CLICK:RefCell<Option<Retained<NSEvent>>>=const{RefCell::new(None)};
    static CHOICE: Cell<Option<usize>> = const {Cell::new(None)};
    static POINTER: RefCell<Vec<(Phase,NSPoint,NSPoint)>>=const{RefCell::new(Vec::new())};
}
enum Phase {
    Down,
    Drag,
    Up,
}
fn pointer(mtm: MainThreadMarker, phase: Phase, event: &NSEvent) {
    let local = event.locationInWindow();
    let Some(window) = event.window(mtm) else {
        return;
    };
    let origin = window.frame().origin;
    POINTER.with(|events| events.borrow_mut().push((phase, local, origin)));
}
define_class!(
    #[unsafe(super(NSImageView))]
    #[thread_kind=MainThreadOnly]
    struct PanelView;
    impl PanelView {
        #[unsafe(method(acceptsFirstMouse:))]
        fn first_mouse(&self,_event:Option<&NSEvent>)->bool{true}
        #[unsafe(method(mouseDown:))]
        fn clicked(&self,event:&NSEvent){
            pointer(self.mtm(),Phase::Down,event);
        }
        #[unsafe(method(mouseDragged:))]
        fn dragged(&self,event:&NSEvent){ pointer(self.mtm(),Phase::Drag,event); }
        #[unsafe(method(mouseUp:))]
        fn released(&self,event:&NSEvent){ pointer(self.mtm(),Phase::Up,event); }
        #[unsafe(method(trayClicked:))]
        fn tray_clicked(&self,_sender:&NSStatusBarButton) {
            TRAY_CLICK.with(|event|*event.borrow_mut()=NSApplication::sharedApplication(self.mtm()).currentEvent());
        }
        #[unsafe(method(choose:))]
        fn choose(&self,sender:&NSMenuItem){CHOICE.set(Some(sender.tag() as usize));}
        #[unsafe(method(rightMouseDown:))]
        fn right(&self,_event:&NSEvent){CHOICE.set(Some(usize::MAX));}
    }
);

fn front() -> i32 {
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .map_or(0, |p| p.processIdentifier())
        .max(0)
}
fn ax_window(pid: i32) -> u64 {
    unsafe {
        if pid <= 0 || !AXIsProcessTrusted() {
            return 0;
        }
        let app = AXUIElementCreateApplication(pid);
        if app.is_null() {
            return 0;
        }
        AXUIElementSetMessagingTimeout(app, 0.06);
        let mut elem = null();
        let ok = AXUIElementCopyAttributeValue(app, ns_string!("AXFocusedUIElement"), &mut elem);
        CFRelease(app);
        if ok != 0 || elem.is_null() {
            return 0;
        }
        let hash = CFHash(elem) as u64;
        CFRelease(elem);
        hash
    }
}

struct Mac {
    manager: GlobalHotKeyManager,
    shortcut: Option<HotKey>,
    esc: HotKey,
    panel: Retained<NSPanel>,
    view: Retained<PanelView>,
    item: Retained<NSStatusItem>,
    prefs: settings::Window,
    actions: Vec<Action>,
    field: Option<field::Field>,
    mode: Mode,
    last_pin: Option<(i32, i32)>,
    mtm: MainThreadMarker,
}
impl System for Mac {
    fn bind(&mut self, k: Chord) -> bool {
        let Some(next) = k.mac() else {
            return false;
        };
        if self.manager.register(next).is_err() {
            return false;
        }
        if let Some(old) = self.shortcut.replace(next) {
            let _ = self.manager.unregister(old);
        }
        true
    }
    fn escape(&mut self, on: bool) {
        if on {
            let _ = self.manager.register(self.esc);
        } else {
            let _ = self.manager.unregister(self.esc);
        }
    }
    fn focus(&self) -> Focus {
        let pid = front();
        if pid == std::process::id() as i32 {
            return Focus::default();
        }
        Focus(pid as u64, ax_window(pid))
    }
    fn modifiers(&self) -> bool {
        unsafe { CGEventSourceFlagsState(0) & 0x1e0000 != 0 }
    }
    fn begin(&mut self) -> InputMode {
        let (mode, field) = field::capture();
        self.field = field;
        mode
    }
    fn end(&mut self) {
        self.field = None;
    }
    fn revise(&mut self, old: &str, new: &str) -> Result<(), super::WriteError> {
        self.field
            .as_ref()
            .ok_or("Поле изменилось")?
            .revise(old, new)
            .map_err(Into::into)
    }
    fn insert(&mut self, s: &str) -> Result<(), &'static str> {
        let pid = front();
        unsafe {
            if !AXIsProcessTrusted() {
                CGRequestPostEventAccess();
                return Err("Разрешите универсальный доступ");
            }
            if pid <= 0 {
                return Err("Нет активного окна");
            }
            // Limit the packet to twenty UTF-16 units. Never split a surrogate pair.
            let mut chunks = Vec::new();
            let mut buf = Vec::new();
            for c in s.chars() {
                if buf.len() + c.len_utf16() > 20 {
                    chunks.push(std::mem::take(&mut buf));
                }
                buf.extend_from_slice(c.encode_utf16(&mut [0u16; 2]));
            }
            chunks.push(buf);
            for text in chunks {
                if front() != pid {
                    return Err("Фокус изменился");
                }
                for down in [true, false] {
                    let e = CGEventCreateKeyboardEvent(null(), 0, down);
                    if e.is_null() {
                        return Err("Нет доступа к вводу");
                    }
                    CGEventSetFlags(e, 0);
                    CGEventKeyboardSetUnicodeString(e, text.len(), text.as_ptr());
                    CGEventPostToPid(pid, e);
                    CFRelease(e);
                }
            }
        }
        Ok(())
    }
}
impl Mac {
    fn new(mtm: MainThreadMarker) -> Result<Self, String> {
        let bounds = NSRect::new(NSPoint::new(0., 0.), NSSize::new(40., 40.));
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            bounds,
            NSWindowStyleMask::NonactivatingPanel,
            NSBackingStoreType::Buffered,
            false,
        );
        unsafe {
            panel.setReleasedWhenClosed(false);
        }
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setBecomesKeyOnlyIfNeeded(true);
        panel.setHidesOnDeactivate(false);
        panel.setHasShadow(false);
        panel.setFloatingPanel(true);
        panel.setLevel(25);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        let view: Retained<PanelView> =
            unsafe { msg_send![PanelView::alloc(mtm),initWithFrame:bounds] };
        view.setImageScaling(NSImageScaling::ScaleAxesIndependently);
        panel.setContentView(Some(&view));
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(-1.);
        if let Some(button) = item.button(mtm) {
            unsafe {
                button.setTarget(Some(&view));
                button.setAction(Some(sel!(trayClicked:)));
            }
            button.sendActionOn(NSEventMask::LeftMouseUp | NSEventMask::RightMouseUp);
            let png = ui::icon(36, true).encode_png().map_err(|e| e.to_string())?;
            if let Some(img) = NSImage::initWithData(NSImage::alloc(), &NSData::from_vec(png)) {
                img.setSize(NSSize::new(18., 18.));
                img.setTemplate(true);
                button.setImage(Some(&img));
                button.setToolTip(Some(ns_string!("SKVOZA VOICE Clean (GigaAM v3)")));
            }
        }
        let manager = GlobalHotKeyManager::new().map_err(|e| e.to_string())?;
        Ok(Self {
            manager,
            shortcut: None,
            esc: HotKey::new(None, Code::Escape),
            panel,
            view,
            item,
            prefs: settings::Window::new(mtm),
            actions: vec![],
            field: None,
            mode: Mode::Hidden,
            last_pin: None,
            mtm,
        })
    }
    fn build_menu(&mut self, rows: &[Menu]) -> Retained<NSMenu> {
        let menu = NSMenu::new(self.mtm);
        menu.setAutoenablesItems(false);
        for row in rows {
            let item = match row {
                Menu::Rule => NSMenuItem::separatorItem(self.mtm),
                Menu::Item(label, act, on) => unsafe {
                    let item = NSMenuItem::initWithTitle_action_keyEquivalent(
                        NSMenuItem::alloc(self.mtm),
                        &NSString::from_str(label),
                        Some(sel!(choose:)),
                        ns_string!(""),
                    );
                    item.setTarget(Some(&self.view));
                    item.setTag(self.actions.len() as isize);
                    self.actions.push(*act);
                    if *on == Some(true) {
                        item.setState(1);
                    }
                    item
                },
                Menu::Group(label, children) => {
                    let item = NSMenuItem::new(self.mtm);
                    item.setTitle(&NSString::from_str(label));
                    let sub = self.build_menu(children);
                    sub.setTitle(&NSString::from_str(label));
                    item.setSubmenu(Some(&sub));
                    item
                }
                Menu::Note(label) => {
                    let item = NSMenuItem::new(self.mtm);
                    item.setTitle(&NSString::from_str(label));
                    item.setEnabled(false);
                    item
                }
            };
            menu.addItem(&item);
        }
        menu
    }
    fn draw(&mut self, a: &App) {
        if a.mode == Mode::Hidden {
            self.panel.orderOut(None);
            self.mode = a.mode;
            return;
        }
        let (w, h) = ui::size(a.mode);
        let (w, h) = (w as f64, h as f64);
        if a.mode != self.mode || self.last_pin != a.pinned {
            self.last_pin = a.pinned;
            let p = a
                .pinned
                .map(|(x, y)| NSPoint::new(x as f64, y as f64))
                .unwrap_or_else(|| NSEvent::mouseLocation());
            let screens = NSScreen::screens(self.mtm);
            let mut bounds = NSScreen::mainScreen(self.mtm)
                .map(|s| s.visibleFrame())
                .unwrap_or_else(|| NSRect::new(NSPoint::new(0., 0.), NSSize::new(1280., 720.)));
            for screen in screens.iter() {
                let b = screen.frame();
                if (b.origin.x..b.origin.x + b.size.width).contains(&p.x)
                    && (b.origin.y..b.origin.y + b.size.height).contains(&p.y)
                {
                    bounds = screen.visibleFrame();
                    break;
                }
            }
            let (x, y) = if a.pinned.is_some() {
                (p.x, p.y)
            } else if self.mode.active() && a.mode != Mode::Opening {
                let old = self.panel.frame();
                (old.origin.x + (old.size.width - w) / 2., old.origin.y)
            } else {
                (
                    p.x - w / 2.,
                    if p.y + h + 20. > bounds.origin.y + bounds.size.height {
                        p.y - h - 28.
                    } else {
                        p.y + 20.
                    },
                )
            };
            let origin = NSPoint::new(
                x.min(bounds.origin.x + bounds.size.width - w)
                    .max(bounds.origin.x),
                y.min(bounds.origin.y + bounds.size.height - h)
                    .max(bounds.origin.y),
            );
            self.panel
                .setFrame_display(NSRect::new(origin, NSSize::new(w, h)), false);
            if a.mode != self.mode {
                self.panel.orderFrontRegardless();
            }
            self.mode = a.mode;
        }
        let scale = self.panel.backingScaleFactor().clamp(1., 3.) as f32;
        let pix = ui::render(a, scale);
        if let Ok(png) = pix.encode_png()
            && let Some(img) = NSImage::initWithData(NSImage::alloc(), &NSData::from_vec(png))
        {
            img.setSize(NSSize::new(w, h));
            self.view.setImage(Some(&img));
        }
    }
    fn poll(&mut self, a: &mut App) {
        if let Some(event) = TRAY_CLICK.with(|p| p.borrow_mut().take()) {
            if event.r#type() == NSEventType::RightMouseUp
                || event
                    .modifierFlags()
                    .contains(NSEventModifierFlags::Control)
                || a.mode.active()
            {
                self.actions.clear();
                let menu = self.build_menu(&a.menu());
                if let Some(button) = self.item.button(self.mtm) {
                    NSMenu::popUpContextMenu_withEvent_forView(&menu, &event, &button);
                }
            } else {
                a.act(Action::Settings, self);
            }
        }
        for action in self.prefs.events(a) {
            a.act(action, self);
        }
        if let Some(tag) = CHOICE.take() {
            if tag == usize::MAX {
                a.act(Action::Cancel, self);
            } else if let Some(&act) = self.actions.get(tag) {
                a.act(act, self);
            }
        }
        for (phase, point, origin) in POINTER.take() {
            let x = point.x as f32;
            let y = ui::size(a.mode).1 as f32 - point.y as f32;
            let screen = (
                (origin.x + point.x).round() as i32,
                (origin.y + point.y).round() as i32,
            );
            match phase {
                Phase::Down => a.press(
                    (origin.x.round() as i32, origin.y.round() as i32),
                    screen,
                    x,
                    y,
                    1.,
                ),
                Phase::Drag => a.motion(screen),
                Phase::Up => {
                    a.motion(screen);
                    if let Some(act) = a.release(x, y) {
                        a.act(act, self);
                    }
                }
            }
        }
        while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
            if event.state() != HotKeyState::Pressed {
                continue;
            }
            if self.shortcut.is_some_and(|k| k.id() == event.id()) {
                if a.prefs.capturing() {
                    a.act(Action::Key(a.key), self);
                    continue;
                }
                if a.prefs.open {
                    a.prefs.close();
                    self.prefs.sync(a);
                }
                a.act(Action::Toggle, self);
            } else if event.id() == self.esc.id() {
                a.act(Action::Cancel, self);
            }
        }
        if a.mode != Mode::Hidden {
            let p = self.panel.mouseLocationOutsideOfEventStream();
            a.point(p.x as f32, ui::size(a.mode).1 as f32 - p.y as f32);
        }
        a.tick(self);
        if a.quit {
            NSApplication::sharedApplication(self.mtm).terminate(None);
            return;
        }
        if a.dirty {
            self.prefs.sync(a);
            self.draw(a);
            a.dirty = false;
        }
    }
}

pub fn run() -> Result<(), String> {
    autoreleasepool(|_| {
        let mtm = MainThreadMarker::new().ok_or("AppKit требует основной поток")?;
        let ns = NSApplication::sharedApplication(mtm);
        ns.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        let mut mac = Mac::new(mtm)?;
        let app = App::new(&mut mac);
        let state = RefCell::new((mac, app));
        let callback = RcBlock::new(move |_timer: NonNull<NSTimer>| {
            if let Ok(mut pair) = state.try_borrow_mut() {
                let (os, app) = &mut *pair;
                os.poll(app);
            }
        });
        let _timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_repeats_block(1. / 60., true, &callback)
        };
        ns.run();
        Ok(())
    })
}
