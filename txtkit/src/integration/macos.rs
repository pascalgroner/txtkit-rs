//! Default applications on macOS, through the system (no administrator rights; macOS asks the user to
//! confirm a change). Only the packaged app can be a default: the system knows applications by bundle.

use super::{is_default, set_default_type, App, Handlers};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send, msg_send_id, sel};
use objc2_foundation::{NSString, NSURL};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

#[link(name = "UniformTypeIdentifiers", kind = "framework")]
extern "C" {}

/// Which application had a type before, beside the settings.
const PREVIOUS: &str = "previous-apps.json";

struct System;

fn workspace() -> io::Result<Retained<AnyObject>> {
    // SAFETY: a class method without arguments that returns an object.
    let workspace: Retained<AnyObject> = unsafe { msg_send_id![class!(NSWorkspace), sharedWorkspace] };
    // SAFETY: every object answers `respondsToSelector:`.
    let modern: bool = unsafe { msg_send![&workspace, respondsToSelector: sel!(setDefaultApplicationAtURL:toOpenContentType:completionHandler:)] };
    if modern { Ok(workspace) } else { Err(io::Error::other("choosing default apps here needs macOS 12; use Get Info in Finder")) }
}

fn uniform_type(identifier: &str) -> Option<Retained<AnyObject>> {
    // SAFETY: `typeWithIdentifier:` takes a string and returns a type or nil.
    unsafe { msg_send_id![class!(UTType), typeWithIdentifier: &*NSString::from_str(identifier)] }
}

fn app_at(url: &NSURL) -> Option<App> {
    // SAFETY: `bundleWithURL:` returns a bundle or nil, `bundleIdentifier` a string or nil.
    let (id, path) = unsafe {
        let bundle: Option<Retained<AnyObject>> = msg_send_id![class!(NSBundle), bundleWithURL: url];
        let id: Option<Retained<NSString>> = msg_send_id![&bundle?, bundleIdentifier];
        (id?, url.path()?)
    };
    Some(App { id: id.to_string(), path: PathBuf::from(path.to_string()) })
}

impl Handlers for System {
    fn content_type(&self, ext: &str) -> io::Result<String> {
        let name = NSString::from_str(ext.trim_start_matches('.'));
        // SAFETY: `typeWithFilenameExtension:` returns a type or nil; a type has an identifier.
        let identifier: Option<Retained<NSString>> = unsafe {
            let found: Option<Retained<AnyObject>> = msg_send_id![class!(UTType), typeWithFilenameExtension: &*name];
            found.map(|t| msg_send_id![&t, identifier])
        };
        identifier.map(|i| i.to_string()).ok_or_else(|| io::Error::other(format!("macOS knows no type for {ext}")))
    }

    fn default_app(&self, content_type: &str) -> Option<App> {
        let (workspace, content_type) = (workspace().ok()?, uniform_type(content_type)?);
        // SAFETY: takes a type and returns the application's URL or nil.
        let url: Option<Retained<NSURL>> = unsafe { msg_send_id![&workspace, URLForApplicationToOpenContentType: &*content_type] };
        app_at(&*url?)
    }

    fn set_default(&mut self, content_type: &str, app: &Path) -> io::Result<()> {
        let workspace = workspace()?;
        let kind = uniform_type(content_type).ok_or_else(|| io::Error::other(format!("macOS knows no type {content_type}")))?;
        // SAFETY: a file URL from a path string.
        let url = unsafe { NSURL::fileURLWithPath(&NSString::from_str(&app.display().to_string())) };
        let (tx, rx) = std::sync::mpsc::channel();
        let done = RcBlock::new(move |error: *mut AnyObject| {
            // SAFETY: nil or an NSError that lives for the duration of the handler.
            let text = unsafe { error.as_ref() }.map(|e| {
                let text: Retained<NSString> = unsafe { msg_send_id![e, localizedDescription] };
                text.to_string()
            });
            let _ = tx.send(text);
        });
        // SAFETY: the arguments match the method's signature; the block is copied by the system.
        let _: () = unsafe { msg_send![&workspace, setDefaultApplicationAtURL: &*url, toOpenContentType: &*kind, completionHandler: &*done] };
        // The handler runs after the user has answered the system's question.
        match rx.recv() {
            Ok(None) => Ok(()),
            Ok(Some(e)) => Err(io::Error::other(e)),
            Err(_) => Err(io::Error::other("macOS gave no answer")),
        }
    }
}

fn own() -> io::Result<App> {
    // SAFETY: the main bundle and its URL always exist; `app_at` checks the identifier.
    let url: Retained<NSURL> = unsafe {
        let bundle: Retained<AnyObject> = msg_send_id![class!(NSBundle), mainBundle];
        msg_send_id![&bundle, bundleURL]
    };
    app_at(&url).ok_or_else(|| io::Error::other("only the txtkit app (txtkit.app) can be a default application"))
}

pub fn unavailable() -> Option<String> {
    own().map(drop).and_then(|()| workspace().map(drop)).err().map(|e| e.to_string())
}

pub fn is_on(ext: &str) -> bool {
    own().is_ok_and(|own| is_default(&System, &own, ext))
}

/// The name of the application that opens this type now.
pub fn opened_by(ext: &str) -> Option<String> {
    let app = System.default_app(&System.content_type(ext).ok()?)?;
    app.path.file_stem().map(|n| n.to_string_lossy().into_owned())
}

pub fn set(ext: &str, on: bool) -> io::Result<()> {
    let own = own()?;
    let file = crate::paths::AppPaths::locate().dir.join(PREVIOUS);
    let mut previous: BTreeMap<String, PathBuf> = match std::fs::read(&file) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
        Err(e) => return Err(e),
    };
    set_default_type(&mut System, &mut previous, &own, ext, on)?;
    let text = serde_json::to_vec(&previous).map_err(io::Error::other)?;
    crate::core::fileio::atomic_write_private(&file, &text)
}
