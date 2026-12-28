//! Quit from the menu, Cmd+Q, the Dock or a logout. AppKit would end the process without closing
//! the window. When there is something to ask, the quit is held back and the window is closed
//! instead, which shows the usual prompt; otherwise it goes through and `on_exit` saves.

use std::ffi::CStr;
use std::sync::atomic::{AtomicBool, Ordering};

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Sel};
use objc2::{ffi, msg_send, sel};
use objc2_app_kit::{NSApplication, NSApplicationTerminateReply};
use objc2_foundation::MainThreadMarker;

static MUST_ASK: AtomicBool = AtomicBool::new(false);

/// Kept up to date by the app: would closing the window show the prompt?
pub fn set_must_ask(on: bool) {
    MUST_ASK.store(on, Ordering::Relaxed);
}

extern "C" fn should_terminate(_delegate: &AnyObject, _cmd: Sel, app: &NSApplication) -> NSApplicationTerminateReply {
    if !MUST_ASK.load(Ordering::Relaxed) {
        return NSApplicationTerminateReply::NSTerminateNow;
    }
    // SAFETY: AppKit calls this on the main thread; the messages are standard AppKit ones.
    unsafe {
        app.unhide(None);
        #[allow(deprecated)] // the replacement needs macOS 14
        app.activateIgnoringOtherApps(true);
        for window in app.windows().iter() {
            let Some(delegate) = window.delegate() else { continue };
            let closes: bool = msg_send![&*delegate, respondsToSelector: sel!(windowShouldClose:)];
            if !closes {
                continue;
            }
            window.deminiaturize(None);
            // The same message the close button sends; it also reaches a minimised window.
            let _: bool = msg_send![&delegate, windowShouldClose: &window];
        }
    }
    NSApplicationTerminateReply::NSTerminateCancel
}

/// Add `applicationShouldTerminate:` to the window library's application delegate, which has none.
/// Call once the event loop exists.
pub fn install() {
    let method: extern "C" fn(&AnyObject, Sel, &NSApplication) -> NSApplicationTerminateReply = should_terminate;
    // SAFETY: the function matches the method's signature, NSUInteger (id, SEL, id).
    let added = unsafe { add_to_delegate(sel!(applicationShouldTerminate:), std::mem::transmute::<extern "C" fn(&AnyObject, Sel, &NSApplication) -> NSApplicationTerminateReply, unsafe extern "C" fn()>(method), c"Q@:@") };
    if !added {
        crate::applog::warn("applicationShouldTerminate: not added: Quit does not ask about unsaved changes");
    }
}

/// Add a method to the class of the window library's application delegate, which lacks it.
///
/// # Safety
/// `imp` must be a function with the signature that `types` and `selector` describe.
pub(super) unsafe fn add_to_delegate(selector: Sel, imp: unsafe extern "C" fn(), types: &CStr) -> bool {
    let Some(mtm) = MainThreadMarker::new() else { return false };
    // SAFETY: reading the delegate on the main thread.
    let Some(delegate) = (unsafe { NSApplication::sharedApplication(mtm).delegate() }) else { return false };
    // SAFETY: every protocol object is an Objective-C object.
    let delegate: &AnyObject = unsafe { &*(Retained::as_ptr(&delegate).cast::<AnyObject>()) };
    let class: *const AnyClass = delegate.class();
    // SAFETY: the caller guarantees that `imp` fits; the class lives as long as the program.
    let added = unsafe { ffi::class_addMethod(class as *mut ffi::objc_class, selector.as_ptr(), Some(imp), types.as_ptr()) };
    added != ffi::NO
}
