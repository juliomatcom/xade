//! How long ago the user last touched the mouse or keyboard, to yield the OS cursor to them.

/// Seconds since the last hardware input; `None` where it cannot be told (Windows and Linux rely
/// on the stop shortcut).
#[cfg(target_os = "macos")]
pub(crate) fn seconds_since_input() -> Option<f64> {
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(state: i32, event_type: u32) -> f64;
    }
    /// `kCGEventSourceStateHIDSystemState`.
    const HID_SYSTEM_STATE: i32 = 1;
    /// `kCGAnyInputEventType`.
    const ANY_INPUT: u32 = u32::MAX;
    // SAFETY: both arguments are documented constants; the call only reads a timer and needs no
    // permission.
    Some(unsafe { CGEventSourceSecondsSinceLastEventType(HID_SYSTEM_STATE, ANY_INPUT) })
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn seconds_since_input() -> Option<f64> {
    None
}
