//! Preferences are a key window. The separate recording panel stays nonactivating.
use super::super::preferences::{self as prefs, Input};
use super::*;
thread_local! {
    static EDITING: Cell<bool> = const{Cell::new(false)};
    static EVENTS: RefCell<Vec<(Input,f32,f32)>> = const{RefCell::new(Vec::new())};
}
fn enqueue(input: Input, x: f32, y: f32) {
    EVENTS.with(|q| q.borrow_mut().push((input, x, y)));
}
fn key_event(event: &NSEvent) -> bool {
    let f = event.modifierFlags();
    let mut mods = 0;
    for (flag, mask) in [
        (NSEventModifierFlags::Option, 1),
        (NSEventModifierFlags::Control, 2),
        (NSEventModifierFlags::Shift, 4),
        (NSEventModifierFlags::Command, 8),
    ] {
        if f.contains(flag) {
            mods |= mask;
        }
    }
    let Some(k) = Chord::from_mac(event.keyCode(), mods) else {
        return false;
    };
    if !event.isARepeat() {
        enqueue(Input::Keys(k), 0., 0.);
    }
    true
}
define_class!(
    #[unsafe(super(NSWindow))]
    #[thread_kind=MainThreadOnly]
    struct PreferencesWindow;
    impl PreferencesWindow {
        #[unsafe(method(performKeyEquivalent:))]
        fn equivalent(&self,event:&NSEvent)->bool{
            if EDITING.get() && event.r#type()==NSEventType::KeyDown {key_event(event)}else{
            unsafe{msg_send![super(self),performKeyEquivalent:event]}}
        }
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self)->bool{true}
        #[unsafe(method(performClose:))]
        fn close_from_menu(&self,_sender:Option<&objc2::runtime::AnyObject>){enqueue(Input::Escape,0.,0.);}
    }
);
define_class!(
    #[unsafe(super(NSImageView))]
    #[thread_kind=MainThreadOnly]
    struct SettingsView;
    impl SettingsView{
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_keys(&self)->bool{true}
        #[unsafe(method(acceptsFirstMouse:))]
        fn first_mouse(&self,_event:Option<&NSEvent>)->bool{true}
        #[unsafe(method(mouseDown:))]
        fn down(&self,event:&NSEvent){
            let p=event.locationInWindow();
            let x=p.x as f32;
            let y=(self.bounds().size.height-p.y)as f32;
            if prefs::draggable(x,y) && let Some(w)=self.window(){
                w.performWindowDragWithEvent(event);
            }else{enqueue(Input::Down,x,y);}
        }
        #[unsafe(method(mouseUp:))]
        fn up(&self,event:&NSEvent){
            let p=event.locationInWindow();
            enqueue(Input::Up,p.x as f32,(self.bounds().size.height-p.y)as f32);
        }
        #[unsafe(method(scrollWheel:))]
        fn scroll(&self,event:&NSEvent){
            if event.scrollingDeltaY().abs()>0.05{
                enqueue(if event.scrollingDeltaY()>0.{Input::WheelUp}else{Input::WheelDown},0.,0.);
            }
        }
        #[unsafe(method(keyDown:))]
        fn key(&self,event:&NSEvent){
            if event.keyCode()==13 && event.modifierFlags().contains(NSEventModifierFlags::Command) && !EDITING.get(){enqueue(Input::Escape,0.,0.);}else{key_event(event);}
        }
    }
);
pub(super) struct Window {
    win: Retained<PreferencesWindow>,
    view: Retained<SettingsView>,
    mtm: MainThreadMarker,
    shown: bool,
    last_position: Option<(i32, i32)>,
    was_key: bool,
}
impl Window {
    pub fn new(mtm: MainThreadMarker) -> Self {
        let frame = NSRect::new(
            NSPoint::new(0., 0.),
            NSSize::new(prefs::WIDTH as f64, prefs::BASE as f64),
        );
        let win: Retained<PreferencesWindow> = unsafe {
            msg_send![PreferencesWindow::alloc(mtm),
            initWithContentRect:frame,styleMask:NSWindowStyleMask::Borderless,backing:NSBackingStoreType::Buffered,defer:false]
        };
        unsafe {
            win.setReleasedWhenClosed(false);
        }
        win.setTitle(ns_string!("SKVOZA VOICE Clean (GigaAM v3) — Настройки диктовки"));
        win.setOpaque(false);
        win.setBackgroundColor(Some(&NSColor::clearColor()));
        win.setHasShadow(true);
        win.setHidesOnDeactivate(false);
        let view: Retained<SettingsView> =
            unsafe { msg_send![SettingsView::alloc(mtm),initWithFrame:frame] };
        view.setImageScaling(NSImageScaling::ScaleAxesIndependently);
        win.setContentView(Some(&view));
        Self {
            win,
            view,
            mtm,
            shown: false,
            last_position: None,
            was_key: false,
        }
    }
    pub fn events(&mut self, a: &mut App) -> Vec<Action> {
        let mut out = vec![];
        for (event, x, y) in EVENTS.with(|q| q.take()) {
            if let Some(act) = prefs::input(a, event, x, y) {
                out.push(act);
            }
        }
        if self.shown {
            let key = self.win.isKeyWindow();
            if self.was_key && !key {
                let _ = prefs::input(a, Input::CancelPress, 0., 0.);
            }
            self.was_key = key;
            let p = self.win.mouseLocationOutsideOfEventStream();
            let xy = (p.x.floor() as i32, p.y.floor() as i32);
            if self.last_position != Some(xy) {
                self.last_position = Some(xy);
                let x = p.x as f32;
                let y = prefs::height(a) as f32 - p.y as f32;
                let _ = prefs::input(a, Input::Move, x, y);
            }
        }
        out
    }
    pub fn sync(&mut self, a: &mut App) {
        EDITING.set(a.prefs.editing());
        if !a.prefs.open {
            if self.shown {
                self.win.orderOut(None);
                self.shown = false;
                self.last_position = None;
            }
            return;
        }
        let size = NSSize::new(prefs::WIDTH as f64, prefs::height(a) as f64);
        let old = self.win.frame();
        if old.size != size {
            self.win.setFrame_display(
                NSRect::new(
                    NSPoint::new(old.origin.x, old.origin.y + old.size.height - size.height),
                    size,
                ),
                false,
            );
        }
        if !self.shown {
            self.win.center();
        }
        let scale = self.win.backingScaleFactor().clamp(1., 3.) as f32;
        let mut pix = prefs::render(a, scale);
        let (width, height) = (pix.width() as usize, pix.height() as usize);
        let r = (12. * scale) as usize;
        for y in 0..r {
            for x in 0..r {
                let d = ((r - x) as f32 - 0.5).hypot((r - y) as f32 - 0.5);
                let alpha = (r as f32 + 0.5 - d).clamp(0., 1.);
                for i in [x, width - 1 - x] {
                    for j in [y, height - 1 - y] {
                        let n = (j * width + i) * 4;
                        for value in &mut pix.data_mut()[n..n + 4] {
                            *value = (*value as f32 * alpha) as u8;
                        }
                    }
                }
            }
        }
        if let Ok(png) = pix.encode_png()
            && let Some(image) = NSImage::initWithData(NSImage::alloc(), &NSData::from_vec(png))
        {
            image.setSize(size);
            self.view.setImage(Some(&image));
        }
        if a.prefs.raise || !self.shown {
            NSApplication::sharedApplication(self.mtm).activate();
            self.win.makeKeyAndOrderFront(None);
            self.win.makeFirstResponder(Some(&self.view));
            self.shown = true;
            a.prefs.raise = false;
        }
    }
}
