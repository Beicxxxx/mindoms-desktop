//! Mindoms supervisor.
//!
//! Starts each shell component (desktop, menu bar, Dock) as its own process from the directory
//! of this executable, then waits for all of them to exit. Restart policy, IPC and session
//! integration come later.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode};

use fluent_bundle::FluentArgs;
use mindoms_common::Component;
use mindoms_i18n::{Localizer, SupportedLocale};
use windows::Win32::Globalization::GetUserDefaultLocaleName;

/// Maximum locale name length, including the terminating null (`LOCALE_NAME_MAX_LENGTH`).
const LOCALE_NAME_MAX_LENGTH: usize = 85;

fn user_locale_tag() -> Option<String> {
    let mut buf = [0u16; LOCALE_NAME_MAX_LENGTH];
    // SAFETY: `buf` is a valid, writable buffer of the length passed in the slice.
    let len = unsafe { GetUserDefaultLocaleName(&mut buf) };
    // `len` counts the terminating null; 0 means failure.
    let len = usize::try_from(len).ok().filter(|&n| n > 0)?;
    Some(String::from_utf16_lossy(&buf[..len - 1]))
}

fn component_path(dir: &Path, component: Component) -> PathBuf {
    dir.join(format!(
        "{}{}",
        component.executable_stem(),
        std::env::consts::EXE_SUFFIX
    ))
}

fn args_for(component: Component) -> FluentArgs<'static> {
    let mut args = FluentArgs::new();
    args.set("component", component.executable_stem());
    args
}

fn main() -> ExitCode {
    mindoms_common::logging::init("mindoms-shell");

    let locale = user_locale_tag()
        .map(|tag| SupportedLocale::negotiate(&tag))
        .unwrap_or(SupportedLocale::FALLBACK);
    let l10n = match Localizer::new(locale) {
        Ok(l10n) => l10n,
        Err(err) => {
            tracing::error!("cannot load messages for {}: {err}", locale.tag());
            return ExitCode::FAILURE;
        }
    };
    tracing::info!(
        "{} {} — {} ({})",
        l10n.format("app-name", None),
        mindoms_common::VERSION,
        l10n.format("app-tagline", None),
        l10n.locale().tag()
    );

    let dir = match std::env::current_exe() {
        Ok(exe) => exe.parent().map(Path::to_path_buf).unwrap_or_default(),
        Err(err) => {
            tracing::error!("cannot locate own executable: {err}");
            return ExitCode::FAILURE;
        }
    };

    let mut children: Vec<(Component, Child)> = Vec::new();
    let mut failed = false;
    for component in Component::ALL {
        let path = component_path(&dir, component);
        tracing::info!(
            "{}",
            l10n.format("shell-starting", Some(&args_for(component)))
        );
        match Command::new(&path).spawn() {
            Ok(child) => children.push((component, child)),
            Err(err) => {
                tracing::error!("cannot start {}: {err}", path.display());
                failed = true;
            }
        }
    }

    for (component, mut child) in children {
        match child.wait() {
            Ok(status) => tracing::info!(
                "{} ({status})",
                l10n.format("shell-exited", Some(&args_for(component)))
            ),
            Err(err) => {
                tracing::error!("cannot wait for {}: {err}", component.executable_stem());
                failed = true;
            }
        }
    }

    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
