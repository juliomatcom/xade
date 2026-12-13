//! Keeps the computer from idling to sleep while a phone is connected.

/// Holds the platform's sleep assertion until dropped.
pub struct SleepGuard {
    #[cfg(target_os = "macos")]
    id: u32,
    /// The requirement is per thread, so a dedicated one holds it until this is dropped.
    #[cfg(windows)]
    _stop: std::sync::mpsc::Sender<()>,
}

#[cfg(target_os = "macos")]
mod imp {
    use super::SleepGuard;
    use std::ffi::{c_char, c_void};

    type CFStringRef = *const c_void;

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringCreateWithCString(
            alloc: *const c_void,
            c_str: *const c_char,
            encoding: u32,
        ) -> CFStringRef;
        fn CFRelease(cf: *const c_void);
    }

    #[link(name = "IOKit", kind = "framework")]
    extern "C" {
        fn IOPMAssertionCreateWithName(
            assertion_type: CFStringRef,
            level: u32,
            name: CFStringRef,
            id: *mut u32,
        ) -> i32;
        fn IOPMAssertionRelease(id: u32) -> i32;
    }

    const UTF8: u32 = 0x0800_0100;
    const LEVEL_ON: u32 = 255;

    impl SleepGuard {
        /// `None` when the system refuses; the relay still works, the computer may just sleep.
        pub fn acquire() -> Option<Self> {
            // SAFETY: both strings are NUL-terminated literals, created and released here;
            // the id out-pointer is a live local.
            unsafe {
                let kind = CFStringCreateWithCString(
                    std::ptr::null(),
                    c"PreventUserIdleSystemSleep".as_ptr(),
                    UTF8,
                );
                let name = CFStringCreateWithCString(
                    std::ptr::null(),
                    c"Xade Remote Relay active".as_ptr(),
                    UTF8,
                );
                let mut id = 0u32;
                let rc = if kind.is_null() || name.is_null() {
                    -1
                } else {
                    IOPMAssertionCreateWithName(kind, LEVEL_ON, name, &mut id)
                };
                for s in [kind, name] {
                    if !s.is_null() {
                        CFRelease(s);
                    }
                }
                (rc == 0).then_some(SleepGuard { id })
            }
        }
    }

    impl Drop for SleepGuard {
        fn drop(&mut self) {
            // SAFETY: `id` came from a successful `IOPMAssertionCreateWithName`.
            unsafe {
                IOPMAssertionRelease(self.id);
            }
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::SleepGuard;
    use windows_sys::Win32::System::Power::{
        SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED,
    };

    impl SleepGuard {
        pub fn acquire() -> Option<Self> {
            let (tx, rx) = std::sync::mpsc::channel::<()>();
            std::thread::Builder::new()
                .name("xade-sleep-guard".into())
                .spawn(move || {
                    // SAFETY: plain flag calls with no pointers, on this thread only.
                    unsafe {
                        SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
                    }
                    // Returns when the guard (the sender) is dropped.
                    let _ = rx.recv();
                    // SAFETY: as above; clears what this thread set.
                    unsafe {
                        SetThreadExecutionState(ES_CONTINUOUS);
                    }
                })
                .ok()?;
            Some(SleepGuard { _stop: tx })
        }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod imp {
    use super::SleepGuard;

    impl SleepGuard {
        pub fn acquire() -> Option<Self> {
            Some(SleepGuard {})
        }
    }
}
