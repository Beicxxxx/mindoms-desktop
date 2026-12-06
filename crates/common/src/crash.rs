//! Crash records (M1 plan "外壳崩溃时留下诊断记录", SUP-34).
//!
//! * Rust panics: the message and a backtrace go to the log and to
//!   `crash-<process>-<pid>-<time>.txt` in the log folder.
//! * Native exceptions (access violations …): the exception code, the faulting module and the
//!   offset inside it, plus a backtrace, go to the same kind of file. Then the process's own
//!   restore callback runs (e.g. show the Windows taskbar again), and the exception continues
//!   to the system.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::OnceLock;

use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::Diagnostics::Debug::{SetUnhandledExceptionFilter, EXCEPTION_POINTERS};
use windows::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
    GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};

const EXCEPTION_CONTINUE_SEARCH: i32 = 0;

static PROCESS: OnceLock<String> = OnceLock::new();
static RESTORE: OnceLock<fn()> = OnceLock::new();

fn crash_file_path() -> PathBuf {
    let name = PROCESS.get().map(String::as_str).unwrap_or("mindoms");
    let stamp = crate::time::log_timestamp()
        .replace([':', ' '], "-")
        .replace('.', "-");
    crate::paths::log_dir().join(format!("crash-{name}-{}-{stamp}.txt", std::process::id()))
}

fn write_record(text: &str) -> Option<PathBuf> {
    let path = crash_file_path();
    let _ = std::fs::create_dir_all(path.parent()?);
    let mut f = std::fs::File::create(&path).ok()?;
    f.write_all(text.as_bytes()).ok()?;
    Some(path)
}

/// Install the panic hook and the native exception filter. `restore` runs once on a crash to
/// undo this process's changes to the system (keep it short and non-allocating where possible).
pub fn install(process_name: &str, restore: Option<fn()>) {
    let _ = PROCESS.set(process_name.to_owned());
    if let Some(r) = restore {
        let _ = RESTORE.set(r);
    }

    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let bt = std::backtrace::Backtrace::force_capture();
        let thread = std::thread::current();
        let mut text = String::new();
        let _ = writeln!(
            text,
            "{} {} {} panicked on thread '{}'",
            crate::PRODUCT_NAME,
            PROCESS.get().map(String::as_str).unwrap_or("?"),
            crate::VERSION,
            thread.name().unwrap_or("<unnamed>")
        );
        let _ = writeln!(text, "{info}");
        let _ = writeln!(text, "\nbacktrace:\n{bt}");
        let file = write_record(&text);
        tracing::error!(
            "panic: {info}; crash record: {}",
            file.as_deref()
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        );
        run_restore();
        default(info);
    }));

    // SAFETY: registers a process-wide filter function with the correct signature.
    unsafe {
        SetUnhandledExceptionFilter(Some(exception_filter));
    }
}

fn run_restore() {
    static RAN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if RAN.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    if let Some(r) = RESTORE.get() {
        r();
    }
}

/// Module path and offset for an address.
pub fn module_and_offset(addr: usize) -> (String, usize) {
    let mut module = HMODULE::default();
    // SAFETY: FROM_ADDRESS interprets the pointer as an address inside a module; the out
    // parameter is valid; UNCHANGED_REFCOUNT means no FreeLibrary is needed.
    let ok = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            windows::core::PCWSTR(addr as *const u16),
            &mut module,
        )
    };
    if ok.is_err() || module.is_invalid() {
        return ("<unknown module>".into(), addr);
    }
    let mut buf = [0u16; 1024];
    // SAFETY: valid module handle and buffer.
    let n = unsafe { GetModuleFileNameW(Some(module), &mut buf) } as usize;
    (
        String::from_utf16_lossy(&buf[..n]),
        addr.wrapping_sub(module.0 as usize),
    )
}

unsafe extern "system" fn exception_filter(info: *const EXCEPTION_POINTERS) -> i32 {
    let mut text = String::new();
    // SAFETY: the system passes a valid EXCEPTION_POINTERS for the duration of the call.
    let rec = unsafe { info.as_ref().and_then(|i| i.ExceptionRecord.as_ref()) };
    if let Some(r) = rec {
        let addr = r.ExceptionAddress as usize;
        let (module, offset) = module_and_offset(addr);
        let _ = writeln!(
            text,
            "{} {} {} crashed: exception 0x{:08X} at {module}+0x{offset:X}",
            crate::PRODUCT_NAME,
            PROCESS.get().map(String::as_str).unwrap_or("?"),
            crate::VERSION,
            r.ExceptionCode.0 as u32,
        );
    }
    let bt = std::backtrace::Backtrace::force_capture();
    let _ = writeln!(text, "\nbacktrace:\n{bt}");
    let file = write_record(&text);
    tracing::error!(
        "{}; crash record: {}",
        text.lines().next().unwrap_or("native exception"),
        file.as_deref()
            .map(|p| p.display().to_string())
            .unwrap_or_default()
    );
    run_restore();
    EXCEPTION_CONTINUE_SEARCH
}

/// Deliberately crash, for the acceptance test of the crash record (`--test-crash`).
pub fn trigger_test_crash(native: bool) -> ! {
    if native {
        // SAFETY: intentionally invalid write to raise an access violation.
        unsafe {
            std::ptr::write_volatile(std::ptr::null_mut::<u32>(), 1);
        }
    }
    panic!("test crash requested with --test-crash");
}
