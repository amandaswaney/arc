//! Crash reports: what there is to hand over when Arc stops.
//!
//! Every way to die leaves a text file in `crash-reports` beside the exe, and
//! where Windows can make one a small memory picture (`.dmp`) with the same
//! name: a mistake in our own code (the panic hook), a fault in native code
//! (Windows' exception filter), a start that failed, and a window that no
//! longer answers. An end that nothing inside the process can see (killed, or
//! a fast fail) is written down by the watchdog, which outlives it.
//!
//! A report holds the reason, where it happened, the version, the Windows
//! build, the screens and the last lines of the log. No settings, no texts, no
//! clipboard. Nothing is ever sent anywhere.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use windows::Win32::Foundation::{CloseHandle, HMODULE, HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{CREATE_ALWAYS, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_WRITE, FILE_SHARE_READ};
use windows::Win32::System::Diagnostics::Debug::{
    EXCEPTION_POINTERS, MINIDUMP_EXCEPTION_INFORMATION, MiniDumpNormal, MiniDumpWithThreadInfo, MiniDumpWithUnloadedModules, MiniDumpWriteDump, RtlCaptureStackBackTrace,
    SetUnhandledExceptionFilter,
};
use windows::Win32::System::LibraryLoader::{GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW};
use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, SetThreadStackGuarantee};
use windows::Win32::UI::WindowsAndMessaging::{IDYES, MB_ICONERROR, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO, MessageBoxW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_NULL};
use windows::core::{HSTRING, PCWSTR, w};

/// So many lines of the log go into a report.
const LINES: usize = 200;
/// Older reports than the newest so many go.
const KEEP: usize = 20;
/// The log on disk starts again at this size (bytes); the one before is kept.
const LOG_MAX: u64 = 256 * 1024;
/// How often the window is asked whether it still answers, and how long it may take.
const ASK_EVERY: Duration = Duration::from_secs(15);
const ANSWER_MS: u32 = 5000;
/// This many crashes within `SAFE_WITHIN` make the next start a careful one.
const SAFE_AFTER: usize = 2;
const SAFE_WITHIN: Duration = Duration::from_secs(5 * 60);

/// Started as `arc.exe --crashed <file>`: says what happened.
const TELL: &str = "--crashed";

static LOG: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
static STARTED: OnceLock<Instant> = OnceLock::new();
static SAFE: OnceLock<bool> = OnceLock::new();
/// One report is enough: a second fault while writing the first ends it.
static DONE: AtomicBool = AtomicBool::new(false);
static WINDOW: AtomicIsize = AtomicIsize::new(0);

fn beside_exe(name: &str) -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join(name))).unwrap_or_else(|| PathBuf::from(name))
}

/// Where the reports are.
pub fn folder() -> PathBuf {
    if let Some(dir) = crate::store::folder() {
        return dir.join("crash-reports");
    }
    beside_exe("crash-reports")
}

fn log_file() -> PathBuf {
    folder().join("arc.log")
}

/// Says which run is going on: its number, until it ends as it should.
fn running_file() -> PathBuf {
    folder().join("running.txt")
}

/// Keeps a line for the next report, and on disk for an end without one.
pub fn remember(line: &str) {
    let line = format!("{} {line}", chrono::Local::now().format("%m-%d %H:%M:%S%.3f"));
    // A fault may have come while the lock was held: then it is left out.
    if let Ok(mut log) = LOG.try_lock() {
        if log.len() == LINES {
            log.pop_front();
        }
        log.push_back(line.clone());
    }
    if STARTED.get().is_some() {
        let _ = append(&log_file(), &line);
    }
}

fn append(path: &Path, line: &str) -> std::io::Result<()> {
    if std::fs::metadata(path).is_ok_and(|m| m.len() > LOG_MAX) {
        let _ = std::fs::rename(path, path.with_extension("old.log"));
    }
    writeln!(std::fs::OpenOptions::new().create(true).append(true).open(path)?, "{line}")
}

/// From here on every crash is written down. First thing in `main`.
pub fn watch() {
    let _ = std::fs::create_dir_all(folder());
    let _ = STARTED.set(Instant::now());
    let _ = SAFE.set(crashes_lately(&folder(), SystemTime::now()) >= SAFE_AFTER);
    std::panic::set_hook(Box::new(|info| {
        let what = info.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| info.payload().downcast_ref::<String>().cloned());
        let at = info.location().map_or_else(|| "somewhere".to_string(), |l| format!("{}:{}", l.file(), l.line()));
        let thread = std::thread::current().name().unwrap_or("unnamed").to_string();
        stopped("panic", &format!("{}\n  at {at}, on the thread \"{thread}\"", what.unwrap_or_default()), None);
    }));
    unsafe {
        // Room to write a report after the stack has run out.
        let mut room = 64 * 1024;
        let _ = SetThreadStackGuarantee(&mut room);
        SetUnhandledExceptionFilter(Some(on_fault));
    }
}

/// This run is the app: until `ended`, its end counts as a crash.
pub fn running() {
    let _ = std::fs::write(running_file(), std::process::id().to_string());
    remember(&format!("--- Arc {} started{}", version(), if careful() { ", carefully" } else { "" }));
}

/// After a restart the file is already the next copy's.
fn no_longer_running() {
    let file = running_file();
    if std::fs::read_to_string(&file).is_ok_and(|t| t.trim() == std::process::id().to_string()) {
        let _ = std::fs::remove_file(file);
    }
}

/// It ends as it should.
pub fn ended() {
    WINDOW.store(0, Ordering::Relaxed);
    no_longer_running();
    remember("--- Arc ended");
}

/// It crashed again and again just now: what is new and only for the eyes
/// (the characters, the glass's rim) stays away this time.
pub fn careful() -> bool {
    *SAFE.get().unwrap_or(&false)
}

fn crashes_lately(dir: &Path, now: SystemTime) -> usize {
    let Ok(all) = std::fs::read_dir(dir) else { return 0 };
    all.flatten()
        .filter(|f| is_report(&f.file_name().to_string_lossy()))
        .filter_map(|f| f.metadata().ok()?.modified().ok())
        .filter(|t| now.duration_since(*t).is_ok_and(|d| d < SAFE_WITHIN))
        .count()
}

fn is_report(name: &str) -> bool {
    name.starts_with("crash-") && name.ends_with(".txt")
}

fn version() -> String {
    format!("{} ({})", env!("CARGO_PKG_VERSION"), env!("ARC_BUILD"))
}

/// A start that failed, or an error the app can't go on from.
pub fn fatal(what: &str) {
    stopped("fatal error", what, None);
}

unsafe extern "system" fn on_fault(info: *const EXCEPTION_POINTERS) -> i32 {
    const EXECUTE_HANDLER: i32 = 1;
    let (mut code, mut at) = (0u32, 0usize);
    let mut more = String::new();
    unsafe {
        if let Some(r) = info.as_ref().and_then(|i| i.ExceptionRecord.as_ref()) {
            code = r.ExceptionCode.0 as u32;
            at = r.ExceptionAddress as usize;
            if code == 0xC000_0005 && r.NumberParameters >= 2 {
                let how = match r.ExceptionInformation[0] { 0 => "reading", 1 => "writing", _ => "running" };
                more = format!(" while {how} 0x{:x}", r.ExceptionInformation[1]);
            }
        }
    }
    stopped("native fault", &format!("0x{code:08X} ({}) in {}{more}", fault_name(code), place(at)), Some(info));
    EXECUTE_HANDLER
}

fn fault_name(code: u32) -> &'static str {
    match code {
        0xC000_0005 => "access violation",
        0xC000_00FD => "stack overflow",
        0xC000_001D => "illegal instruction",
        0xC000_0094 => "division by zero",
        0xC000_0374 => "damaged heap",
        0xC000_0409 => "fast fail",
        0xC000_0135 => "a DLL is missing",
        0xC000_0139 => "a function is missing in a DLL",
        0xC06D_007E | 0xC06D_007F => "a delayed DLL is missing",
        0x4000_0015 => "aborted",
        _ => "unknown",
    }
}

/// `module.dll+0x1234` for an address in this process.
fn place(at: usize) -> String {
    let mut m = HMODULE::default();
    let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    unsafe {
        if at == 0 || GetModuleHandleExW(flags, PCWSTR(at as *const u16), &mut m).is_err() {
            return format!("0x{at:x}");
        }
        let mut name = [0u16; 520];
        let n = GetModuleFileNameW(Some(m), &mut name) as usize;
        let path = String::from_utf16_lossy(&name[..n]);
        format!("{}+0x{:x}", path.rsplit('\\').next().unwrap_or("?"), at - m.0 as usize)
    }
}

/// Where this thread is: every step as `module+offset`.
fn steps() -> Vec<usize> {
    let mut at = [std::ptr::null_mut(); 62];
    let n = unsafe { RtlCaptureStackBackTrace(1, &mut at, None) } as usize;
    at[..n].iter().map(|p| *p as usize).collect()
}

fn stopped(kind: &str, what: &str, fault: Option<*const EXCEPTION_POINTERS>) {
    if DONE.swap(true, Ordering::SeqCst) {
        return;
    }
    // The steps first and bare: finding their names takes more, and may fail.
    let bare = steps().into_iter().map(place).collect::<Vec<_>>().join("\n  ");
    let path = new_path(&folder());
    let text = report(kind, what, &bare);
    let _ = std::fs::write(&path, &text);
    no_longer_running();
    let named = std::backtrace::Backtrace::force_capture().to_string();
    let _ = std::fs::write(&path, format!("{text}\nSteps by name\n{named}\n"));
    tidy(&folder());
    tell(&path);
    // Last: in a process this broken, making the picture may fail too.
    dump(&path.with_extension("dmp"), fault);
}

fn new_path(dir: &Path) -> PathBuf {
    let _ = std::fs::create_dir_all(dir);
    dir.join(format!("crash-{}.txt", chrono::Local::now().format("%Y-%m-%d_%H-%M-%S")))
}

fn report(kind: &str, what: &str, steps: &str) -> String {
    let mut t = String::new();
    let up = STARTED.get().map_or(0, |s| s.elapsed().as_secs());
    let _ = writeln!(t, "Arc crash report\n================\nWhat      {kind}\nWhy       {what}\nWhen      {}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S %:z"));
    let _ = writeln!(t, "Running   {}:{:02}:{:02}", up / 3600, up / 60 % 60, up % 60);
    let _ = writeln!(t, "Version   {}", version());
    let _ = writeln!(t, "Windows   build {}", crate::winver::build());
    let _ = writeln!(t, "Careful   {}", if careful() { "yes" } else { "no" });
    let screens = std::panic::catch_unwind(crate::monitors::enumerate).unwrap_or_default();
    for m in screens {
        let _ = writeln!(t, "Screen    {}x{} at {},{}, {:.0}%{}", m.rect.width(), m.rect.height(), m.rect.left, m.rect.top, m.scale * 100.0, if m.primary { ", main" } else { "" });
    }
    let _ = writeln!(t, "\nSteps\n  {steps}\n\nLast of the log");
    match LOG.try_lock() {
        Ok(log) => log.iter().for_each(|l| {
            let _ = writeln!(t, "  {l}");
        }),
        Err(_) => t.push_str("  (in use; see arc.log)\n"),
    }
    t
}

/// A small picture of the process for a debugger: threads and their stacks.
fn dump(path: &Path, fault: Option<*const EXCEPTION_POINTERS>) {
    unsafe {
        let Ok(file) = CreateFileW(&HSTRING::from(path.as_os_str()), FILE_GENERIC_WRITE.0, FILE_SHARE_READ, None, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, None) else { return };
        let info = fault.map(|f| MINIDUMP_EXCEPTION_INFORMATION { ThreadId: GetCurrentThreadId(), ExceptionPointers: f as *mut _, ClientPointers: false.into() });
        let kind = MiniDumpNormal | MiniDumpWithThreadInfo | MiniDumpWithUnloadedModules;
        let made = MiniDumpWriteDump(GetCurrentProcess(), GetCurrentProcessId(), file, kind, info.as_ref().map(|i| i as *const _), None, None);
        let _ = CloseHandle(file);
        if made.is_err() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Only the newest reports stay.
fn tidy(dir: &Path) {
    let Ok(all) = std::fs::read_dir(dir) else { return };
    let mut names: Vec<String> = all.flatten().filter_map(|f| f.file_name().into_string().ok()).filter(|n| is_report(n)).collect();
    names.sort();
    for n in names.iter().rev().skip(KEEP) {
        let path = dir.join(n);
        let _ = std::fs::remove_file(path.with_extension("dmp"));
        let _ = std::fs::remove_file(path);
    }
}

/// Another process says it: this one may not be able to any more.
fn tell(report: &Path) {
    if cfg!(test) {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).arg(TELL).arg(report).spawn();
    }
}

/// The report after `--crashed`, when this run is there to say it.
pub fn to_tell(args: &[String]) -> Option<PathBuf> {
    let i = args.iter().position(|a| a == TELL)?;
    args.get(i + 1).map(PathBuf::from)
}

pub fn say(report: &Path) {
    let name = report.file_name().unwrap_or_default().to_string_lossy().to_string();
    let words = format!("Arc stopped working, and wrote down why:\n\n{name}\n\nWindows' own taskbar comes back by itself. Open the folder with the report?");
    let pressed = unsafe { MessageBoxW(None, &HSTRING::from(words), w!("Arc"), MB_YESNO | MB_ICONERROR | MB_TOPMOST | MB_SETFOREGROUND) };
    if pressed == IDYES {
        let _ = std::process::Command::new("explorer.exe").arg(format!("/select,{}", report.display())).spawn();
    }
}

/// The watchdog: process `pid` has ended, with `code`. Whether it went without
/// a word, and then that is written down.
pub fn after(pid: u32, code: Option<u32>) -> bool {
    let silent = std::fs::read_to_string(running_file()).is_ok_and(|t| t.trim() == pid.to_string());
    if !silent {
        return false;
    }
    let _ = std::fs::remove_file(running_file());
    let code = code.unwrap_or_default();
    // Task Manager's "End task" gives 1.
    let why = if code == 1 { "ended from outside (Task Manager, or another program)".to_string() } else { format!("0x{code:08X} ({})", fault_name(code)) };
    let tail = std::fs::read_to_string(log_file()).unwrap_or_default();
    let mut last: Vec<&str> = tail.lines().rev().take(LINES).collect();
    last.reverse();
    let text = format!("{}  {}\n", report("ended without a report", &why, "(none: seen from outside)"), last.join("\n  "));
    let path = new_path(&folder());
    let _ = std::fs::write(&path, text);
    // Ending it on purpose needs no message.
    if code != 1 {
        tell(&path);
    }
    true
}

/// Asks the window now and then whether it still answers, and writes down
/// where everything stands when it doesn't. Once per run.
pub fn watch_window(hwnd: HWND) {
    WINDOW.store(hwnd.0 as isize, Ordering::Relaxed);
    let ask = || {
        let mut missed = 0;
        loop {
            std::thread::sleep(ASK_EVERY);
            let h = WINDOW.load(Ordering::Relaxed);
            if h == 0 {
                return;
            }
            let answered = unsafe { SendMessageTimeoutW(HWND(h as *mut _), WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, ANSWER_MS, None) }.0 != 0;
            missed = if answered { 0 } else { missed + 1 };
            // Twice, so waking from sleep isn't taken for it.
            if missed == 2 && WINDOW.load(Ordering::Relaxed) != 0 {
                let path = new_path(&folder());
                let why = format!("no answer for {} seconds; it may still come back", 2 * ASK_EVERY.as_secs());
                let _ = std::fs::write(&path, report("not responding", &why, "(the .dmp file has every thread)"));
                dump(&path.with_extension("dmp"), None);
                remember("the window doesn't answer; a report was written");
                return;
            }
        }
    };
    let _ = std::thread::Builder::new().name("crash-watch".into()).stack_size(128 * 1024).spawn(ask);
}

/// `arc.exe --crash-test panic|fault|thread|silent|fatal`: to see that reports
/// are written.
pub fn test(args: &[String]) -> bool {
    let Some(i) = args.iter().position(|a| a == "--crash-test") else { return false };
    running();
    remember("crash test asked for");
    match args.get(i + 1).map(String::as_str) {
        Some("fault") => unsafe { std::ptr::write_volatile(std::hint::black_box(8 as *mut u32), 1) },
        Some("thread") => {
            let _ = std::thread::Builder::new().name("worker".into()).spawn(|| panic!("a crash test on another thread")).map(|t| t.join());
        }
        // As if Windows had ended it on the spot: only the watchdog can tell.
        Some("silent") => {
            let dog = crate::taskbar::watchdog::spawn();
            std::thread::sleep(Duration::from_secs(2));
            std::mem::forget(dog);
            std::process::exit(0xC000_0409u32 as i32)
        }
        Some("fatal") => fatal("a crash test at the start"),
        _ => panic!("a crash test"),
    }
    true
}


#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("arc-crash-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_report_says_what_why_and_which_version() {
        let t = report("panic", "index out of bounds\n  at src/x.rs:1", "arc.exe+0x10");
        for w in ["What      panic", "Why       index out of bounds", "src/x.rs:1", env!("CARGO_PKG_VERSION"), env!("ARC_BUILD"), "Windows   build", "arc.exe+0x10", "Last of the log"] {
            assert!(t.contains(w), "{w} in {t}");
        }
    }

    #[test]
    fn only_the_newest_reports_stay_with_their_dumps() {
        let d = dir("tidy");
        for i in 0..KEEP + 3 {
            let p = d.join(format!("crash-2027-01-01_00-00-{i:02}.txt"));
            std::fs::write(&p, "x").unwrap();
            std::fs::write(p.with_extension("dmp"), "x").unwrap();
        }
        std::fs::write(d.join("arc.log"), "x").unwrap();
        tidy(&d);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2 * KEEP + 1);
        assert!(!d.join("crash-2027-01-01_00-00-02.txt").exists() && d.join("crash-2027-01-01_00-00-03.dmp").exists());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn crashing_again_and_again_counts_only_lately() {
        let d = dir("lately");
        let now = SystemTime::now();
        assert_eq!(crashes_lately(&d, now), 0);
        for n in ["crash-a.txt", "crash-b.txt", "crash-b.dmp", "arc.log"] {
            std::fs::write(d.join(n), "x").unwrap();
        }
        assert_eq!(crashes_lately(&d, SystemTime::now()), 2);
        assert_eq!(crashes_lately(&d, SystemTime::now() + SAFE_WITHIN * 2), 0);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn an_address_is_named_by_its_module() {
        let here = place(report as *const () as usize);
        assert!(here.contains(".exe+0x"), "{here}");
        assert_eq!(place(0), "0x0");
    }

    #[test]
    fn the_report_to_show_comes_after_its_flag() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(to_tell(&a(&["arc.exe", "--crashed", r"C:\a\crash-1.txt"])), Some(PathBuf::from(r"C:\a\crash-1.txt")));
        assert_eq!(to_tell(&a(&["arc.exe", "--settings"])), None);
    }
}
