//! Icon loading off the UI thread. The worker asks the shell for each image; the UI thread
//! turns finished pixels into Direct2D bitmaps when the controller window is told.

use std::collections::HashMap;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};

use mindoms_ui::icon::{self, Pixels};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap1, ID2D1DeviceContext};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

type Key = (String, i32);
type Done = Arc<Mutex<Vec<(Key, Option<Pixels>)>>>;

enum State {
    Pending,
    Ready(ID2D1Bitmap1),
    Failed,
}

pub struct Icons {
    tx: Sender<Key>,
    done: Done,
    cache: HashMap<Key, State>,
}

impl Icons {
    /// Start the worker. It posts `msg` to `notify` whenever results are waiting.
    pub fn start(notify: HWND, msg: u32) -> Self {
        let (tx, rx) = channel::<Key>();
        let done: Done = Arc::default();
        let out = done.clone();
        let target = notify.0 as isize;
        let _ = std::thread::Builder::new()
            .name("icons".into())
            .spawn(move || {
                // SAFETY: first COM call on this thread.
                let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
                while let Ok(key) = rx.recv() {
                    let px = icon::shell_image(&key.0, key.1);
                    if px.is_none() {
                        tracing::debug!("no icon for {}", key.0);
                    }
                    out.lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push((key, px));
                    // SAFETY: posting to a window of this process.
                    unsafe {
                        let _ =
                            PostMessageW(Some(HWND(target as *mut _)), msg, WPARAM(0), LPARAM(0));
                    }
                }
            });
        Self {
            tx,
            done,
            cache: HashMap::new(),
        }
    }

    /// The bitmap for `source` at `size` pixels, requesting it if needed.
    pub fn get(&mut self, source: &str, size: i32) -> Option<&ID2D1Bitmap1> {
        let key = (source.to_owned(), size);
        if !self.cache.contains_key(&key) {
            self.cache.insert(key.clone(), State::Pending);
            let _ = self.tx.send(key.clone());
            return None;
        }
        match self.cache.get(&key) {
            Some(State::Ready(b)) => Some(b),
            _ => None,
        }
    }

    /// Forget an image so it is loaded again (the Trash icon after it fills or empties).
    pub fn forget(&mut self, source: &str) {
        self.cache.retain(|k, _| k.0 != source);
    }

    /// Turn finished pixels into bitmaps. Returns whether anything new is ready.
    pub fn collect(&mut self, ctx: &ID2D1DeviceContext) -> bool {
        let done: Vec<_> =
            std::mem::take(&mut *self.done.lock().unwrap_or_else(|e| e.into_inner()));
        let any = !done.is_empty();
        for (key, px) in done {
            let state = match px.map(|p| icon::bitmap_from_pixels(ctx, &p)) {
                Some(Ok(b)) => State::Ready(b),
                _ => State::Failed,
            };
            self.cache.insert(key, state);
        }
        // Keep the cache bounded: drop failed entries so they are retried later.
        if self.cache.len() > 256 {
            self.cache.retain(|_, s| matches!(s, State::Ready(_)));
        }
        any
    }
}
