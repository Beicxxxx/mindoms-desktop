//! The watchdog: a separate, UI-free process that starts the components, restarts them when
//! they hang or crash, and puts Windows back in order when the supervisor dies (SUP-20 to
//! SUP-23, SUP-33, SUP-34).
//!
//! The main thread only runs a message loop for the hot key and the supervisor's notices; all
//! watching happens on a second thread, so a slow ping never delays the emergency hot key.

use std::process::{Child, Command, ExitCode};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::OnceLock;
use std::time::Duration;

use mindoms_common::heartbeat::HeartbeatReader;
use mindoms_common::ipc::{self, component_class, SHELL_CLASS};
use mindoms_common::msgloop::{self, Hidden};
use mindoms_common::win::{exe_dir, now_ms, OwnedHandle, WideString};
use mindoms_common::windows_info::pid_of;
use mindoms_common::{paths, Component};
use mindoms_core::ipc::Message;
use mindoms_core::taskbar::RecoveryState;
use mindoms_core::watchdog::{Action, ComponentWatch, Sample};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, VK_F11,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetSystemMetrics, SendMessageTimeoutW, HWND_MESSAGE, SMTO_ABORTIFHUNG,
    SM_SHUTTINGDOWN, WM_COPYDATA, WM_ENDSESSION, WM_HOTKEY, WM_NULL, WM_QUERYENDSESSION,
};

use crate::restore::{self, Mode};
use crate::supervisor::terminate;
use crate::{instance, WATCHDOG_CLASS};

const BROADCAST_CLASS: &str = "Mindoms.Watchdog.Broadcast";
const HOTKEY_EMERGENCY: i32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    /// The supervisor announced a normal exit (SUP-31).
    ShellQuit,
    /// Ctrl+Alt+Shift+F11 (SUP-33).
    Emergency,
    /// Windows is ending the session.
    SessionEnd,
}

static EVENTS: OnceLock<Sender<Event>> = OnceLock::new();

fn post(e: Event) {
    if let Some(tx) = EVENTS.get() {
        let _ = tx.send(e);
    }
}

unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_COPYDATA => {
            // SAFETY: we are handling WM_COPYDATA right now.
            match unsafe { ipc::decode_copydata(l) } {
                Some(Message::Quit) => {
                    post(Event::ShellQuit);
                    LRESULT(1)
                }
                Some(_) => LRESULT(1),
                None => LRESULT(0),
            }
        }
        WM_HOTKEY if w.0 as i32 == HOTKEY_EMERGENCY => {
            post(Event::Emergency);
            LRESULT(0)
        }
        WM_QUERYENDSESSION => LRESULT(1),
        WM_ENDSESSION => {
            if w.0 != 0 {
                post(Event::SessionEnd);
            }
            LRESULT(0)
        }
        // SAFETY: unhandled messages go to the default procedure.
        _ => unsafe { msgloop::default_proc(h, m, w, l) },
    }
}

/// One watched component.
struct Watched {
    component: Component,
    child: Option<Child>,
    watch: ComponentWatch,
    reader: Option<HeartbeatReader>,
    /// Heartbeat value when (re)started: "ready" once it changes (SUP-22).
    baseline: Option<u64>,
}

impl Watched {
    fn stem(&self) -> &'static str {
        self.component.executable_stem()
    }

    fn start(&mut self) -> std::io::Result<()> {
        let path = exe_dir().join(format!("{}{}", self.stem(), std::env::consts::EXE_SUFFIX));
        let child = Command::new(&path).spawn()?;
        tracing::info!("started {} (pid {})", self.stem(), child.id());
        self.child = Some(child);
        self.watch.on_started(now_ms());
        self.baseline = self.reader.as_ref().map(HeartbeatReader::value);
        Ok(())
    }

    fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(Child::id)
    }

    fn exited(&mut self) -> bool {
        self.child
            .as_mut()
            .is_some_and(|c| !matches!(c.try_wait(), Ok(None)))
    }

    /// Kill and wait up to 5 s (SUP-21).
    fn kill(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let deadline = now_ms() + 5000;
            while now_ms() < deadline && matches!(c.try_wait(), Ok(None)) {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    fn heartbeat(&mut self) -> (u64, bool) {
        if self.reader.is_none() {
            self.reader = HeartbeatReader::open(self.stem());
        }
        let Some(r) = &self.reader else {
            return (0, false);
        };
        let v = r.value();
        let ready = match self.baseline {
            Some(b) => v != b,
            None => v != 0,
        };
        (v, ready)
    }

    /// Empty message with a 1 s timeout and "abort if hung" (SUP-21 signal 2).
    fn ping(&self) -> Option<bool> {
        let pid = self.pid()?;
        let class = WideString::new(component_class(self.stem()));
        let mut after: Option<HWND> = None;
        loop {
            // SAFETY: valid class string; message-only windows.
            let h =
                unsafe { FindWindowExW(Some(HWND_MESSAGE), after, class.as_pcwstr(), None).ok()? };
            if pid_of(h) == pid {
                // SAFETY: bounded by the timeout and "abort if hung".
                let r = unsafe {
                    SendMessageTimeoutW(
                        h,
                        WM_NULL,
                        WPARAM(0),
                        LPARAM(0),
                        SMTO_ABORTIFHUNG,
                        1000,
                        None,
                    )
                };
                return Some(r.0 != 0);
            }
            after = Some(h);
        }
    }
}

fn process_exited(h: &OwnedHandle) -> bool {
    // SAFETY: valid handle.
    unsafe { WaitForSingleObject(h.0, 0) == WAIT_OBJECT_0 }
}

fn shutting_down() -> bool {
    // SAFETY: no arguments.
    unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) != 0 }
}

fn kill_all(list: &mut [Watched]) {
    for w in list.iter_mut() {
        w.kill();
    }
}

fn record_failure(component: &str) {
    let path = paths::state_file();
    let mut state = RecoveryState::load(&path);
    state.last_failure = Some(component.to_owned());
    let _ = state.save(&path);
}

/// Ask the supervisor to exit normally; end it if it does not answer (SUP-33 steps 1–2).
fn stop_shell(shell_pid: u32) {
    let answered = ipc::send(SHELL_CLASS, &Message::Quit, 1000);
    if !(answered && instance::wait_for_exit(shell_pid, 20_000)) {
        tracing::warn!("supervisor did not exit; ending it");
        terminate(shell_pid);
    }
}

fn watch_loop(shell_pid: u32, events: mpsc::Receiver<Event>) -> ! {
    // SAFETY: handle closed by OwnedHandle.
    let shell = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, shell_pid) }
        .map(OwnedHandle)
        .ok();
    let mut list: Vec<Watched> = Component::ALL
        .into_iter()
        .map(|component| Watched {
            component,
            child: None,
            watch: ComponentWatch::new(now_ms()),
            reader: None,
            baseline: None,
        })
        .collect();
    for i in 0..list.len() {
        if let Err(e) = list[i].start() {
            let stem = list[i].stem();
            tracing::error!("cannot start {stem}: {e}");
            give_up(shell_pid, &mut list, stem);
        }
    }

    let mut session_end = false;
    loop {
        match events.recv_timeout(Duration::from_secs(1)) {
            Ok(Event::ShellQuit) => {
                tracing::info!("supervisor is exiting normally");
                // The supervisor stops the components; end any that linger.
                let deadline = now_ms() + 8000;
                while now_ms() < deadline && list.iter_mut().any(|w| !w.exited()) {
                    std::thread::sleep(Duration::from_millis(100));
                }
                kill_all(&mut list);
                restore::exit_now(0);
            }
            Ok(Event::Emergency) => {
                tracing::warn!("emergency hot key pressed");
                stop_shell(shell_pid);
                kill_all(&mut list);
                restore::restore(Mode::Recover);
                restore::exit_now(0);
            }
            Ok(Event::SessionEnd) => session_end = true,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => restore::exit_now(1),
        }

        // SUP-34: supervisor gone without a normal-exit notice.
        if shell.as_ref().is_none_or(process_exited) {
            tracing::warn!("supervisor ended unexpectedly");
            std::thread::sleep(Duration::from_millis(1500));
            if session_end || shutting_down() {
                restore::exit_now(0);
            }
            kill_all(&mut list);
            restore::restore(Mode::Recover);
            restore::exit_now(0);
        }
        if session_end {
            continue;
        }

        for i in 0..list.len() {
            let w = &mut list[i];
            let now = now_ms();
            let action = if w.exited() {
                tracing::warn!("{} exited unexpectedly", w.stem());
                w.child = None;
                w.watch.on_exited(now)
            } else {
                let (heartbeat, ready) = w.heartbeat();
                let ping_ok = if ready { w.ping() } else { None };
                w.watch.check(Sample {
                    now_ms: now,
                    heartbeat,
                    ping_ok,
                    ready,
                })
            };
            match action {
                Action::None => {}
                Action::Restart(reason) => {
                    tracing::warn!("restarting {}: {}", w.stem(), reason.describe());
                    w.kill();
                    std::thread::sleep(Duration::from_millis(500));
                    if let Err(e) = w.start() {
                        tracing::error!("cannot restart {}: {e}", w.stem());
                        let stem = w.stem();
                        give_up(shell_pid, &mut list, stem);
                    }
                }
                Action::GiveUp(reason) => {
                    tracing::error!(
                        "{} keeps failing ({}); no more restarts",
                        w.stem(),
                        reason.describe()
                    );
                    let stem = w.stem();
                    give_up(shell_pid, &mut list, stem);
                }
            }
        }
    }
}

/// SUP-23 / SUP-02: a component cannot run. Stop everything and give Windows its taskbar back.
fn give_up(shell_pid: u32, list: &mut [Watched], component: &str) -> ! {
    record_failure(component);
    stop_shell(shell_pid);
    kill_all(list);
    restore::restore(Mode::Recover);
    restore::exit_now(1)
}

/// Watchdog entry point.
pub fn run(shell_pid: u32) -> ExitCode {
    let (tx, rx) = mpsc::channel();
    let _ = EVENTS.set(tx);

    msgloop::register_class(WATCHDOG_CLASS, Some(wndproc));
    msgloop::register_class(BROADCAST_CLASS, Some(wndproc));
    if msgloop::create_hidden(WATCHDOG_CLASS, Hidden::MessageOnly).is_err() {
        tracing::error!("cannot create the watchdog message window");
    }
    match msgloop::create_hidden(BROADCAST_CLASS, Hidden::TopLevel) {
        Ok(h) => {
            // SAFETY: hot key on our own window.
            let r = unsafe {
                RegisterHotKey(
                    Some(h),
                    HOTKEY_EMERGENCY,
                    MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT,
                    u32::from(VK_F11.0),
                )
            };
            if let Err(e) = r {
                tracing::warn!("cannot register Ctrl+Alt+Shift+F11: {e}");
            }
        }
        Err(e) => tracing::error!("cannot create the watchdog window: {e}"),
    }

    std::thread::spawn(move || watch_loop(shell_pid, rx));
    msgloop::run(None, || {});
    ExitCode::SUCCESS
}
