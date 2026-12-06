//! Mindoms supervisor.
//!
//! One executable, several modes:
//! - no arguments: the supervisor (SUP-01, SUP-02);
//! - `--replace <pid>`: supervisor started by a shell restart (SUP-30);
//! - `--watchdog <pid>`: the watchdog for the supervisor with that process id (SUP-20);
//! - `--quit`: ask a running supervisor to exit and wait up to 20 s (SUP-31, for installers);
//! - `--test-crash` / `--test-crash-native`: crash on purpose to test crash records (SUP-34).

#![cfg_attr(not(test), windows_subsystem = "windows")]

mod instance;
mod restore;
mod supervisor;
mod system;
mod watchdog;

use std::process::ExitCode;

use mindoms_common::ipc::{self, SHELL_CLASS};
use mindoms_common::windows_info::pid_of;
use mindoms_core::ipc::Message;
use mindoms_i18n::{Localizer, SupportedLocale};
use windows::Win32::Globalization::GetUserDefaultLocaleName;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};

/// Message window class of the watchdog.
pub(crate) const WATCHDOG_CLASS: &str = "Mindoms.Watchdog.Message";

/// Maximum locale name length, including the terminating null (`LOCALE_NAME_MAX_LENGTH`).
const LOCALE_NAME_MAX_LENGTH: usize = 85;

fn user_locale_tag() -> Option<String> {
    let mut buf = [0u16; LOCALE_NAME_MAX_LENGTH];
    // SAFETY: `buf` is a valid, writable buffer of the length passed in the slice.
    let len = unsafe { GetUserDefaultLocaleName(&mut buf) };
    let len = usize::try_from(len).ok().filter(|&n| n > 0)?;
    Some(String::from_utf16_lossy(&buf[..len - 1]))
}

#[derive(Debug, PartialEq, Eq)]
enum Mode {
    Supervisor { replace: Option<u32> },
    Watchdog { shell_pid: u32 },
    Quit,
    TestCrash { native: bool },
}

fn parse_args(args: &[String]) -> Result<Mode, String> {
    let pid_after = |i: usize| -> Result<u32, String> {
        args.get(i + 1)
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| format!("{} needs a process id", args[i]))
    };
    match args.first().map(String::as_str) {
        None => Ok(Mode::Supervisor { replace: None }),
        Some("--replace") => Ok(Mode::Supervisor {
            replace: Some(pid_after(0)?),
        }),
        Some("--watchdog") => Ok(Mode::Watchdog {
            shell_pid: pid_after(0)?,
        }),
        Some("--quit") => Ok(Mode::Quit),
        Some("--test-crash") => Ok(Mode::TestCrash { native: false }),
        Some("--test-crash-native") => Ok(Mode::TestCrash { native: true }),
        Some(other) => Err(format!("unknown argument {other}")),
    }
}

/// `--quit`: exit code 0 when no supervisor runs afterwards (SUP-31b).
fn quit_running() -> ExitCode {
    let Some(h) = ipc::find(SHELL_CLASS) else {
        return ExitCode::SUCCESS;
    };
    let pid = pid_of(h);
    ipc::send_to(h, &Message::Quit, 5000);
    if instance::wait_for_exit(pid, 20_000) {
        ExitCode::SUCCESS
    } else {
        tracing::error!("supervisor (pid {pid}) did not exit within 20 s");
        ExitCode::FAILURE
    }
}

fn main() -> ExitCode {
    // Physical pixels everywhere: monitor and work-area rectangles must not be virtualized.
    // SAFETY: called before any window exists.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = match parse_args(&args) {
        Ok(m) => m,
        Err(e) => {
            mindoms_common::logging::init("mindoms-shell");
            tracing::error!("{e}");
            return ExitCode::FAILURE;
        }
    };

    match mode {
        Mode::Watchdog { shell_pid } => {
            mindoms_common::logging::init("mindoms-watchdog");
            mindoms_common::crash::install("mindoms-watchdog", None);
            watchdog::run(shell_pid)
        }
        Mode::Quit => {
            mindoms_common::logging::init("mindoms-shell-quit");
            quit_running()
        }
        Mode::TestCrash { native } => {
            mindoms_common::logging::init("mindoms-shell-test");
            mindoms_common::crash::install("mindoms-shell-test", None);
            mindoms_common::crash::trigger_test_crash(native)
        }
        Mode::Supervisor { replace } => {
            mindoms_common::logging::init("mindoms-shell");
            let locale = user_locale_tag()
                .map(|tag| SupportedLocale::negotiate(&tag))
                .unwrap_or(SupportedLocale::FALLBACK);
            match Localizer::new(locale) {
                Ok(l10n) => tracing::info!(
                    "{} {} — {} ({})",
                    l10n.format("app-name", None),
                    mindoms_common::VERSION,
                    l10n.format("app-tagline", None),
                    l10n.locale().tag()
                ),
                Err(err) => tracing::warn!("cannot load messages for {}: {err}", locale.tag()),
            }
            supervisor::run(replace)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(a: &[&str]) -> Result<Mode, String> {
        parse_args(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn modes() {
        assert_eq!(p(&[]), Ok(Mode::Supervisor { replace: None }));
        assert_eq!(
            p(&["--replace", "42"]),
            Ok(Mode::Supervisor { replace: Some(42) })
        );
        assert_eq!(p(&["--watchdog", "7"]), Ok(Mode::Watchdog { shell_pid: 7 }));
        assert_eq!(p(&["--quit"]), Ok(Mode::Quit));
        assert!(p(&["--watchdog"]).is_err());
        assert!(p(&["--nope"]).is_err());
    }
}
