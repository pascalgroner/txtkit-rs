//! Files opened from Finder ("Open With", double-click, drop on the Dock icon, `open -a`). macOS
//! sends them to the application delegate as `application:openURLs:`, not as command-line
//! arguments, and the window library's delegate has no such method: AppKit then reports that the
//! document cannot be opened. The method has to exist before the launch finishes, because the
//! files of the launch itself are delivered during it.

use std::path::PathBuf;
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::runtime::{AnyObject, Sel};
use objc2::sel;
use objc2_app_kit::{NSApplication, NSApplicationWillFinishLaunchingNotification};
use objc2_foundation::{NSArray, NSNotification, NSNotificationCenter, NSURL};

use crate::core::openinbox::Inbox;

pub static INBOX: Inbox = Inbox::new();

extern "C" fn open_urls(_delegate: &AnyObject, _cmd: Sel, _app: &NSApplication, urls: &NSArray<NSURL>) {
    let mut paths = Vec::new();
    for i in 0..urls.count() {
        // SAFETY: the index is below the count; `isFileURL` and `path` are plain getters.
        let path = unsafe {
            let url = urls.objectAtIndex(i);
            if url.isFileURL() { url.path() } else { None }
        };
        paths.extend(path.map(|p| PathBuf::from(p.to_string())));
    }
    crate::applog::info(&format!("opened by the system: {paths:?}"));
    INBOX.push(paths);
}

fn add_method() {
    let method: extern "C" fn(&AnyObject, Sel, &NSApplication, &NSArray<NSURL>) = open_urls;
    // SAFETY: the function matches the method's signature, void (id, SEL, id, id).
    let added = unsafe { super::macos_quit::add_to_delegate(sel!(application:openURLs:), std::mem::transmute::<extern "C" fn(&AnyObject, Sel, &NSApplication, &NSArray<NSURL>), unsafe extern "C" fn()>(method), c"v@:@@") };
    if !added {
        crate::applog::warn("application:openURLs: not added: files opened from Finder are not received");
    }
}

/// Call before the event loop starts.
pub fn install() {
    let block = RcBlock::new(|_: NonNull<NSNotification>| add_method());
    // SAFETY: AppKit posts this notification once, on the main thread; no queue means the block
    // runs right there, before the launch files are delivered.
    let observer = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(Some(NSApplicationWillFinishLaunchingNotification), None, None, &block)
    };
    // The observation lasts as long as the program.
    std::mem::forget(observer);
}
