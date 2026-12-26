//! Reads the controllers SDL has open 1000 times a second on a thread of its
//! own, so presses are stamped when they happen and not when the next frame
//! asks for them.
//!
//! SDL reads XInput, DirectInput and its HIDAPI controllers only inside
//! `SDL_UpdateJoysticks`, which the event pump calls once a frame, and stamps
//! what changed with the time of that call. This thread makes the same call
//! in between. SDL allows that from any thread (it holds its joystick lock
//! meanwhile); the events wait in SDL's queue and reach
//! [`SdlBackend::handle_event`](super::sdl::SdlBackend::handle_event) with
//! the next frame as before, with a better time.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Time between two reads.
const INTERVAL: Duration = Duration::from_millis(1);

#[derive(Default)]
struct Shared {
    /// Controllers are open; otherwise the thread sleeps.
    active: AtomicBool,
    stop: AtomicBool,
}

/// The reading thread; dropping it ends the thread.
pub struct Poller {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Poller {
    pub fn start() -> Result<Self, String> {
        let shared = Arc::new(Shared::default());
        let state = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name("controllers".into())
            .spawn(move || run(&state))
            .map_err(|e| e.to_string())?;
        Ok(Poller {
            shared,
            thread: Some(thread),
        })
    }

    /// Reads only while there is something to read.
    pub fn set_active(&self, active: bool) {
        if self.shared.active.swap(active, Ordering::Relaxed) != active {
            if let Some(t) = &self.thread {
                t.thread().unpark();
            }
        }
    }
}

fn run(shared: &Shared) {
    // SAFETY: changes only the calling thread's priority; a refusal is
    // harmless (the thread then runs at normal priority).
    unsafe {
        sdl3::sys::thread::SDL_SetCurrentThreadPriority(sdl3::sys::thread::SDL_THREAD_PRIORITY_HIGH)
    };
    while !shared.stop.load(Ordering::Relaxed) {
        if shared.active.load(Ordering::Relaxed) {
            // SAFETY: may be called from any thread, and does nothing when
            // the joystick subsystem isn't running.
            unsafe { sdl3::sys::joystick::SDL_UpdateJoysticks() };
            thread::sleep(INTERVAL);
        } else {
            thread::park();
        }
    }
}

impl Drop for Poller {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}
