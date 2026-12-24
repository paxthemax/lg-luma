//! Keeps the process small: Luma stays loaded behind whatever the TV is showing, which is most
//! of the time.
use std::time::{Duration, Instant};

/// Going back to Home soon after leaving it finds everything still prepared.
const GRACE: Duration = Duration::from_secs(10);

/// Buffers from this size up are returned to the system as soon as they are freed.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const LARGE: libc::c_int = 128 * 1024;

/// Call before the first thread starts. By default glibc gives most threads a heap of their
/// own and, once one large buffer has been freed, keeps later ones for reuse. Luma's workers
/// are idle nearly always, and its large buffers are images decoded once.
pub fn configure() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: plain settings of the C allocator, made before other threads exist.
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2);
        libc::mallopt(libc::M_MMAP_THRESHOLD, LARGE);
        libc::mallopt(libc::M_TRIM_THRESHOLD, LARGE);
    }
}

/// Returns freed memory to the system.
pub fn trim() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: may be called at any time.
    unsafe {
        libc::malloc_trim(0);
    }
}

/// Decides when a hidden Luma gives up what it can load again.
#[derive(Default)]
pub struct Background {
    hidden: Option<Instant>,
    released: bool,
}

impl Background {
    /// Called every time around the main loop. True once per stay in the background.
    pub fn release_due(&mut self, visible: bool, now: Instant) -> bool {
        if visible {
            self.hidden = None;
            return false;
        }
        let since = *self.hidden.get_or_insert(now);
        !self.released && now.duration_since(since) >= GRACE && {
            self.released = true;
            true
        }
    }

    /// True once after coming back from a stay that released something.
    pub fn restore_due(&mut self, visible: bool) -> bool {
        visible && std::mem::take(&mut self.released)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn releases_once_per_stay_in_the_background_and_restores_once() {
        let start = Instant::now();
        let after = |seconds| start + Duration::from_secs(seconds);
        let mut background = Background::default();
        assert!(!background.release_due(true, start));
        assert!(!background.release_due(false, after(1)));
        assert!(!background.release_due(false, after(10)));
        // A short trip to the front starts the wait again.
        assert!(!background.release_due(true, after(10)));
        assert!(!background.restore_due(true));
        assert!(!background.release_due(false, after(11)));
        assert!(!background.release_due(false, after(20)));
        assert!(background.release_due(false, after(21)));
        assert!(!background.release_due(false, after(60)));
        assert!(!background.restore_due(false));
        assert!(!background.release_due(true, after(61)));
        assert!(background.restore_due(true));
        assert!(!background.restore_due(true));
        assert!(!background.release_due(false, after(70)));
        assert!(background.release_due(false, after(80)));
    }
}
