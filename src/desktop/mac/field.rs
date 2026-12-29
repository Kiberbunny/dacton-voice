//! AX keeps all revisions confined to the focused control and the original range.
use super::*;
const CHANGED: &str = "Поле изменилось";
const CF_RANGE: u32 = 4;
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct Range {
    location: isize,
    length: isize,
}
#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXValueGetValue(value: Obj, kind: u32, out: *mut Range) -> bool;
    fn AXValueCreate(kind: u32, range: *const Range) -> Obj;
    fn AXValueGetTypeID() -> usize;
    fn AXUIElementIsAttributeSettable(elem: Obj, key: &NSString, ok: *mut u8) -> i32;
    fn AXUIElementSetAttributeValue(elem: Obj, key: &NSString, value: Obj) -> i32;
    fn AXUIElementCopyParameterizedAttributeValue(
        elem: Obj,
        key: &NSString,
        param: Obj,
        out: *mut Obj,
    ) -> i32;
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFGetTypeID(obj: Obj) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFStringGetLength(obj: Obj) -> isize;
    fn CFStringGetCharacters(obj: Obj, range: Range, buf: *mut u16);
    fn CFEqual(a: Obj, b: Obj) -> u8;
}
struct Owned(Obj);
impl Drop for Owned {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) }
    }
}
impl Owned {
    fn new(p: Obj) -> Option<Self> {
        if p.is_null() { None } else { Some(Self(p)) }
    }
    fn get(&self, key: &NSString) -> Option<Self> {
        let mut v = null();
        if unsafe { AXUIElementCopyAttributeValue(self.0, key, &mut v) } == 0 {
            Self::new(v)
        } else {
            None
        }
    }
    fn matches(&self, s: &str) -> bool {
        unsafe {
            let n = s.encode_utf16().count();
            if CFGetTypeID(self.0) != CFStringGetTypeID() || CFStringGetLength(self.0) != n as isize
            {
                return false;
            }
            let mut buf = vec![0u16; n];
            if n > 0 {
                CFStringGetCharacters(
                    self.0,
                    Range {
                        location: 0,
                        length: n as isize,
                    },
                    buf.as_mut_ptr(),
                );
            }
            buf.iter().copied().eq(s.encode_utf16())
        }
    }
    fn caret(&self) -> Option<isize> {
        let v = self.get(ns_string!("AXSelectedTextRange"))?;
        let mut r = Range::default();
        unsafe {
            (CFGetTypeID(v.0) == AXValueGetTypeID()
                && AXValueGetValue(v.0, CF_RANGE, &mut r)
                && r.length == 0
                && r.location >= 0)
                .then_some(r.location)
        }
    }
    fn writable(&self, key: &NSString) -> bool {
        let mut ok = 0;
        unsafe { AXUIElementIsAttributeSettable(self.0, key, &mut ok) == 0 && ok != 0 }
    }
    fn text_at(&self, range: Range) -> Option<Self> {
        unsafe {
            let r = Self::new(AXValueCreate(CF_RANGE, &range))?;
            let mut value = null();
            if AXUIElementCopyParameterizedAttributeValue(
                self.0,
                ns_string!("AXStringForRange"),
                r.0,
                &mut value,
            ) != 0
            {
                return None;
            }
            Self::new(value)
        }
    }
    fn select(&self, range: Range) -> Result<(), &'static str> {
        unsafe {
            let r = Owned::new(AXValueCreate(CF_RANGE, &range)).ok_or(CHANGED)?;
            if AXUIElementSetAttributeValue(self.0, ns_string!("AXSelectedTextRange"), r.0) != 0 {
                return Err(CHANGED);
            }
        }
        Ok(())
    }
}
pub struct Field {
    app: Owned,
    element: Owned,
    start: isize,
    pid: i32,
}
pub fn capture() -> (InputMode, Option<Field>) {
    let fallback = (InputMode::Append, None);
    let pid = front();
    if pid <= 0 || !unsafe { AXIsProcessTrusted() } {
        return fallback;
    }
    let Some(app) = Owned::new(unsafe { AXUIElementCreateApplication(pid) }) else {
        return fallback;
    };
    unsafe {
        AXUIElementSetMessagingTimeout(app.0, 0.12);
    }
    let Some(element) = app.get(ns_string!("AXFocusedUIElement")) else {
        return fallback;
    };
    unsafe {
        AXUIElementSetMessagingTimeout(element.0, 0.12);
    }
    if element
        .get(ns_string!("AXSubrole"))
        .is_some_and(|s| s.matches("AXSecureTextField"))
    {
        return (InputMode::Blocked, None);
    }
    let Some(start) = element.caret() else {
        return fallback;
    };
    if !element.writable(ns_string!("AXSelectedTextRange"))
        || !element.writable(ns_string!("AXSelectedText"))
        || !element
            .text_at(Range {
                location: start,
                length: 0,
            })
            .is_some_and(|s| s.matches(""))
    {
        return fallback;
    }
    (
        InputMode::Editable,
        Some(Field {
            app,
            element,
            start,
            pid,
        }),
    )
}
impl Field {
    pub fn revise(&self, old: &str, new: &str) -> Result<(), &'static str> {
        let n = old.encode_utf16().count() as isize;
        let e = &self.element;
        let current = self
            .app
            .get(ns_string!("AXFocusedUIElement"))
            .ok_or(CHANGED)?;
        if front() != self.pid
            || unsafe { CFEqual(current.0, e.0) } == 0
            || e.caret() != Some(self.start + n)
        {
            return Err(CHANGED);
        }
        if n > 0
            && !e
                .text_at(Range {
                    location: self.start,
                    length: n,
                })
                .is_some_and(|s| s.matches(old))
        {
            return Err(CHANGED);
        }
        if old == new {
            return Ok(());
        }
        let common = super::super::common_bytes(old, new);
        let same = old[..common].encode_utf16().count() as isize;
        if same != n {
            e.select(Range {
                location: self.start + same,
                length: n - same,
            })?;
        }
        let s = NSString::from_str(&new[common..]);
        if unsafe {
            AXUIElementSetAttributeValue(
                e.0,
                ns_string!("AXSelectedText"),
                (&*s as *const NSString).cast(),
            )
        } != 0
        {
            let _ = e.select(Range {
                location: self.start + n,
                length: 0,
            });
            return Err(CHANGED);
        }
        let end = self.start + new.encode_utf16().count() as isize;
        if e.caret() != Some(end)
            && e.text_at(Range {
                location: self.start,
                length: end - self.start,
            })
            .is_some_and(|s| s.matches(new))
        {
            e.select(Range {
                location: end,
                length: 0,
            })?;
        }
        Ok(())
    }
}
