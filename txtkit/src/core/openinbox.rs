//! Files the operating system asks the running program to open (macOS sends them as events, not
//! as command-line arguments). They arrive before or between frames and are collected here.

use std::path::PathBuf;
use std::sync::Mutex;

type Wake = Box<dyn Fn() + Send>;

pub struct Inbox {
    state: Mutex<(Vec<PathBuf>, Option<Wake>)>,
}

impl Inbox {
    #[allow(clippy::new_without_default)] // used for a `static`
    pub const fn new() -> Self {
        Inbox { state: Mutex::new((Vec::new(), None)) }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, (Vec<PathBuf>, Option<Wake>)> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Called once there is a window: `wake` asks it for a new frame.
    pub fn set_wake(&self, wake: impl Fn() + Send + 'static) {
        self.state().1 = Some(Box::new(wake));
    }

    pub fn push(&self, paths: Vec<PathBuf>) {
        let mut state = self.state();
        state.0.extend(paths);
        if let Some(wake) = &state.1 {
            wake();
        }
    }

    pub fn take(&self) -> Vec<PathBuf> {
        std::mem::take(&mut self.state().0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn files_wait_for_the_window_and_wake_it_later() {
        let inbox = Inbox::new();
        inbox.push(vec!["a.txt".into()]);
        let woken = Arc::new(AtomicUsize::new(0));
        let w = woken.clone();
        inbox.set_wake(move || {
            w.fetch_add(1, Ordering::SeqCst);
        });
        inbox.push(vec!["b.md".into()]);
        assert_eq!(woken.load(Ordering::SeqCst), 1);
        assert_eq!(inbox.take(), [PathBuf::from("a.txt"), PathBuf::from("b.md")]);
        assert!(inbox.take().is_empty());
    }
}
