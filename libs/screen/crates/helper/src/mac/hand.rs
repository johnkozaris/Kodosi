use std::{
    cell::Cell,
    ffi::c_void,
    ptr::{self, NonNull},
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use objc2_core_foundation::{
    CFMachPort, CFRetained, CFRunLoop, CFRunLoopSource, CGPoint, kCFRunLoopCommonModes,
};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventMask, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventTapProxy, CGEventType,
};

use screen::link::WindowId;

use super::app;

const FIRST: Duration = Duration::from_secs(1);
const TWICE: Duration = Duration::from_millis(500);
const ESCAPE: i64 = 53;
const HEARD: [CGEventType; 14] = [
    CGEventType::MouseMoved,
    CGEventType::LeftMouseDown,
    CGEventType::LeftMouseUp,
    CGEventType::LeftMouseDragged,
    CGEventType::RightMouseDown,
    CGEventType::RightMouseUp,
    CGEventType::RightMouseDragged,
    CGEventType::OtherMouseDown,
    CGEventType::OtherMouseUp,
    CGEventType::OtherMouseDragged,
    CGEventType::ScrollWheel,
    CGEventType::KeyDown,
    CGEventType::KeyUp,
    CGEventType::FlagsChanged,
];

static STARTED: OnceLock<Instant> = OnceLock::new();
static LOCAL: AtomicU64 = AtomicU64::new(0);

pub(super) fn busy() -> bool {
    let at = LOCAL.load(Ordering::Relaxed);
    at != 0 && Duration::from_millis(now().saturating_sub(at)) < FIRST
}

fn now() -> u64 {
    u64::try_from(STARTED.get_or_init(Instant::now).elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// What the person at the computer did.
pub(super) enum Touch {
    Key,
    Pointer(CGPoint),
    /// Escape twice takes the window back.
    Stop,
}

pub(super) struct Tap {
    pub(super) target: Option<WindowId>,
    port: CFRetained<CFMachPort>,
    source: CFRetained<CFRunLoopSource>,
    escaped: Cell<Option<Instant>>,
}

impl Tap {
    pub(super) fn new(target: Option<WindowId>) -> Option<Self> {
        let mask = HEARD
            .iter()
            .fold(0, |mask: CGEventMask, kind| mask | 1 << kind.0);
        // A floating command bar can receive keys while the target remains
        // the front normal window. Only annotated events know the recipient.
        let location = if target.is_some() {
            CGEventTapLocation::AnnotatedSessionEventTap
        } else {
            CGEventTapLocation::HIDEventTap
        };
        // SAFETY: the callback only reads the events that it is given, and takes no user data.
        let port = unsafe {
            CGEvent::tap_create(
                location,
                CGEventTapPlacement::TailAppendEventTap,
                CGEventTapOptions::ListenOnly,
                mask,
                Some(heard),
                ptr::null_mut(),
            )
        }?;
        let source = CFMachPort::new_run_loop_source(None, Some(&port), 0)?;
        // SAFETY: `kCFRunLoopCommonModes` is an immutable Core Foundation constant.
        let modes = unsafe { kCFRunLoopCommonModes };
        CFRunLoop::main()?.add_source(Some(&source), modes);
        Some(Self {
            target,
            port,
            source,
            escaped: Cell::new(None),
        })
    }

    pub(super) fn enabled(&self) -> bool {
        CGEvent::tap_is_enabled(&self.port)
    }

    fn heard(&self, kind: CGEventType, event: &CGEvent) -> Option<Touch> {
        let field = |key| CGEvent::integer_value_field(Some(event), key);
        let by_hand = field(CGEventField::EventSourceUnixProcessID) == 0;
        if field(CGEventField::EventSourceUserData) == MARK || self.target.is_some() && !by_hand {
            return None;
        }
        LOCAL.store(now().max(1), Ordering::Relaxed);
        let recipient = field(CGEventField::EventTargetUnixProcessID);
        let direct = recipient <= 0 || recipient == i64::from(self.target?.pid);
        match kind {
            CGEventType::KeyDown if field(CGEventField::KeyboardEventAutorepeat) == 0 => {
                let escape = field(CGEventField::KeyboardEventKeycode) == ESCAPE;
                let before = self.escaped.replace(escape.then(Instant::now));
                if escape && before.is_some_and(|before| before.elapsed() <= TWICE) {
                    self.escaped.set(None);
                    return Some(Touch::Stop);
                }
                direct.then_some(Touch::Key)
            }
            CGEventType::ScrollWheel if field(CGEventField::ScrollWheelEventMomentumPhase) != 0 => {
                None
            }
            CGEventType::LeftMouseDown
            | CGEventType::RightMouseDown
            | CGEventType::OtherMouseDown
            | CGEventType::ScrollWheel => {
                self.escaped.set(None);
                direct.then(|| Touch::Pointer(CGEvent::location(Some(event))))
            }
            _ => None,
        }
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        self.source.invalidate();
        self.port.invalidate();
    }
}

pub(super) const MARK: i64 = 0x4b6f_646f_7369;

unsafe extern "C-unwind" fn heard(
    _proxy: CGEventTapProxy,
    kind: CGEventType,
    event: NonNull<CGEvent>,
    _user: *mut c_void,
) -> *mut CGEvent {
    app::heard(|tap| match kind {
        CGEventType::TapDisabledByTimeout => {
            CGEvent::tap_enable(&tap.port, true);
            None
        }
        CGEventType::TapDisabledByUserInput => None,
        // SAFETY: the event is valid during the call.
        _ => tap.heard(kind, unsafe { event.as_ref() }),
    });
    event.as_ptr()
}
