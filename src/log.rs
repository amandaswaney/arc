//! Debug logging: to the debugger output (view with DebugView), and kept for
//! crash reports (`crash.rs`).

use windows::Win32::System::Diagnostics::Debug::OutputDebugStringW;
use windows::core::HSTRING;

pub fn debug(msg: &str) {
    unsafe { OutputDebugStringW(&HSTRING::from(format!("[arc] {msg}\n"))) }
    crate::crash::remember(msg);
}
