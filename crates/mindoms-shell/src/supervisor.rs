//! The supervisor: owns the Windows-wide changes (hidden taskbars, work areas, full-screen
//! detection) and the component lifecycle around them (SUP-01 to SUP-32, spec 02).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::process::{Command, ExitCode};
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

use mindoms_common::ipc::{self, component_class, SHELL_CLASS};
use mindoms_common::msgloop::{self, Hidden};
use mindoms_common::settings::{self as settings_io, SettingsWriter};
use mindoms_common::win::{hwnd_id, now_ms, WideString};
use mindoms_common::windows_info::{
    frame_bounds, has_caption, is_app, is_desktop_or_taskbar, is_maximized, is_minimized,
    is_shell_window, is_visible, window_rect,
};
use mindoms_common::{paths, Component};
use mindoms_core::geometry::{Edge, Point};
use mindoms_core::ipc::Message;
use mindoms_core::settings::Settings;
use mindoms_core::taskbar::{plan_start, RecoveryState};
use mindoms_core::workarea::{
    compute, ease_out, is_full_screen, keep_inside, ForegroundFacts, MovableFacts, ReapplyThrottle,
    Reservation, SLIDE_MS,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, VK_F12,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowLongW, KillTimer, RegisterWindowMessageW, SetTimer, SetWindowPos,
    EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_SHOW, EVENT_SYSTEM_FOREGROUND,
    EVENT_SYSTEM_MOVESIZEEND, GWL_EXSTYLE, GWL_STYLE, SPI_SETWORKAREA, SWP_ASYNCWINDOWPOS,
    SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
    WM_COPYDATA, WM_DISPLAYCHANGE, WM_ENDSESSION, WM_HOTKEY, WM_QUERYENDSESSION, WM_SETTINGCHANGE,
    WM_TIMER, WS_CAPTION, WS_CHILD, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    WS_THICKFRAME,
};

use crate::restore::{self, Mode};
use crate::{instance, system, WATCHDOG_CLASS};

/// Hidden top-level window that receives broadcasts and hot keys.
const BROADCAST_CLASS: &str = "Mindoms.Shell.Broadcast";
const HOTKEY_QUIT: i32 = 1;
const TIMER_SLIDE: usize = 2;

/// A window sliding back out of the reserved areas (TBW-13).
struct Slide {
    id: u64,
    from: Point,
    to: Point,
    start_ms: u64,
}

struct Supervisor {
    broadcast_hwnd: HWND,
    out: Sender<(String, Message)>,
    /// (component, monitor device) → reservation.
    reservations: HashMap<(String, String), (Edge, i32)>,
    throttle: ReapplyThrottle,
    full_screen: HashMap<String, bool>,
    slides: Vec<Slide>,
    ready: HashSet<String>,
    pids: HashMap<String, u32>,
    started_ms: u64,
    startup_logged: bool,
    last_tick_ms: u64,
    quitting: bool,
    hooks: Vec<HWINEVENTHOOK>,
    taskbar_created: u32,
    settings: Settings,
    writer: SettingsWriter,
}

thread_local! {
    static STATE: RefCell<Option<Supervisor>> = const { RefCell::new(None) };
}

/// Run `f` with the supervisor state, unless it is already borrowed further up the stack.
fn with<R>(f: impl FnOnce(&mut Supervisor) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

fn components() -> impl Iterator<Item = Component> {
    Component::ALL.into_iter()
}

impl Supervisor {
    fn send_all(&self, msg: Message) {
        for c in components() {
            let _ = self
                .out
                .send((component_class(c.executable_stem()), msg.clone()));
        }
    }

    // ---- Work area (TBW-10, TBW-11) ------------------------------------------------------

    fn reservation_for(&self, device: &str) -> Option<Reservation> {
        let mut r = Reservation::default();
        let mut any = false;
        for ((component, monitor), &(edge, px)) in &self.reservations {
            if monitor != device {
                continue;
            }
            any = true;
            if component == Component::MenuBar.executable_stem() && edge == Edge::Top {
                r.top = r.top.max(px);
            } else {
                r.dock = Some((edge, px));
            }
        }
        any.then_some(r)
    }

    fn apply_work_areas(&mut self) {
        let mut changed = false;
        for m in system::monitors() {
            let Some(res) = self.reservation_for(&m.device) else {
                continue;
            };
            let want = compute(m.rect, &res);
            if want != m.work && system::set_work_area(want, false) {
                tracing::debug!("work area of {} set to {want:?}", m.device);
                changed = true;
            }
        }
        if changed {
            system::notify_work_area(system::maximized_windows());
        }
    }

    // ---- Full screen (TBW-20) ------------------------------------------------------------

    fn check_full_screen(&mut self) {
        // SAFETY: no arguments.
        let fg = unsafe { GetForegroundWindow() };
        let mut now: HashMap<String, bool> = system::monitors()
            .into_iter()
            .map(|m| (m.device, false))
            .collect();
        if !fg.0.is_null() {
            // SAFETY: valid (possibly stale) handle; the call tolerates both.
            let mon = unsafe { MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST) };
            if let Some(m) = system::monitor_info(mon) {
                let f = ForegroundFacts {
                    visible: is_visible(fg),
                    minimized: is_minimized(fg),
                    is_shell_desktop_or_taskbar: is_shell_window(fg) || is_desktop_or_taskbar(fg),
                    maximized: is_maximized(fg),
                    has_caption: has_caption(fg),
                    rect: window_rect(fg),
                };
                now.insert(m.device, is_full_screen(&f, m.rect));
            }
        }
        for (device, &on) in &now {
            if self.full_screen.get(device).copied().unwrap_or(false) != on {
                tracing::info!("full screen on {device}: {on}");
                self.send_all(Message::FullScreen {
                    monitor: device.clone(),
                    on,
                });
            }
        }
        self.full_screen = now;
    }

    // ---- Keep windows out of the bars (TBW-13) --------------------------------------------

    fn excluded(h: HWND) -> bool {
        // SAFETY: plain reads of window longs.
        let (style, ex) = unsafe {
            (
                GetWindowLongW(h, GWL_STYLE) as u32,
                GetWindowLongW(h, GWL_EXSTYLE) as u32,
            )
        };
        let caption = style & WS_CAPTION.0 == WS_CAPTION.0;
        !is_visible(h)
            || is_maximized(h)
            || is_minimized(h)
            || is_shell_window(h)
            || is_desktop_or_taskbar(h)
            || ex & (WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0 | WS_EX_NOACTIVATE.0) != 0
            || style & WS_CHILD.0 != 0
            || (style & WS_POPUP.0 != 0 && !caption && style & WS_THICKFRAME.0 == 0)
    }

    fn keep_window_inside(&mut self, h: HWND) {
        if Self::excluded(h) || self.full_screen.values().any(|&v| v) && is_fg(h) {
            return;
        }
        // SAFETY: valid handle.
        let mon = unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) };
        let Some(m) = system::monitor_info(mon) else {
            return;
        };
        if self.reservation_for(&m.device).is_none() {
            return;
        }
        let facts = MovableFacts {
            rect: frame_bounds(h),
            excluded: false,
        };
        let Some(target) = keep_inside(&facts, m.work) else {
            return;
        };
        let (dx, dy) = (target.left - facts.rect.left, target.top - facts.rect.top);
        let r = window_rect(h);
        let id = hwnd_id(h);
        self.slides.retain(|s| s.id != id);
        self.slides.push(Slide {
            id,
            from: Point::new(r.left, r.top),
            to: Point::new(r.left + dx, r.top + dy),
            start_ms: now_ms(),
        });
        // SAFETY: timer on our own window.
        unsafe {
            SetTimer(Some(self.broadcast_hwnd), TIMER_SLIDE, 15, None);
        }
    }

    fn step_slides(&mut self) {
        let now = now_ms();
        self.slides.retain(|s| {
            let t = (now.saturating_sub(s.start_ms)) as f32 / SLIDE_MS;
            let k = ease_out(t);
            let x = s.from.x + ((s.to.x - s.from.x) as f32 * k).round() as i32;
            let y = s.from.y + ((s.to.y - s.from.y) as f32 * k).round() as i32;
            // SAFETY: async positioning never blocks on the target; stale handles fail.
            unsafe {
                let _ = SetWindowPos(
                    mindoms_common::win::hwnd_from_id(s.id),
                    None,
                    x,
                    y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                );
            }
            t < 1.0
        });
        if self.slides.is_empty() {
            // SAFETY: our own timer.
            unsafe {
                let _ = KillTimer(Some(self.broadcast_hwnd), TIMER_SLIDE);
            }
        }
    }

    // ---- Messages from components ---------------------------------------------------------

    fn handle(&mut self, msg: Message) -> Option<ExitRequest> {
        match msg {
            Message::Hello { component, pid } => {
                tracing::info!("{component} started (pid {pid})");
                self.pids.insert(component, pid);
            }
            Message::Ready { component } => {
                tracing::info!("{component} ready");
                self.ready.insert(component);
                if !self.startup_logged
                    && components().all(|c| self.ready.contains(c.executable_stem()))
                {
                    self.startup_logged = true;
                    tracing::info!(
                        "startup complete in {} ms",
                        now_ms().saturating_sub(self.started_ms)
                    );
                }
            }
            Message::Reserve {
                component,
                monitor,
                edge,
                px,
            } => {
                if px <= 0 {
                    self.reservations.remove(&(component, monitor));
                } else {
                    self.reservations.insert((component, monitor), (edge, px));
                }
                self.apply_work_areas();
            }
            Message::Set { key, value } => {
                match settings_io::apply_set(&self.settings, &key, &value) {
                    // The settings watcher sees the write and tells every component (COM-10).
                    Ok(s) => {
                        self.settings = s.clone();
                        self.writer.save(s);
                    }
                    Err(e) => tracing::warn!("rejected setting {key} = {value}: {e}"),
                }
            }
            Message::Quit => return Some(ExitRequest::Exit),
            Message::RestartShell => return Some(ExitRequest::Restart),
            other => tracing::debug!("ignored message {other:?}"),
        }
        None
    }

    fn tick(&mut self) {
        let now = now_ms();
        if now.saturating_sub(self.last_tick_ms) < 1000 {
            return;
        }
        self.last_tick_ms = now;
        if !self.quitting {
            system::hide_taskbars();
            self.apply_work_areas();
            self.check_full_screen();
        }
    }
}

fn is_fg(h: HWND) -> bool {
    // SAFETY: no arguments.
    unsafe { GetForegroundWindow() == h }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExitRequest {
    Exit,
    Restart,
}

// ---- Exit (SUP-30, SUP-31, SUP-32) -------------------------------------------------------

fn begin_exit(req: ExitRequest) -> ! {
    let (hooks, broadcast, pids, already) = STATE
        .with(|s| {
            let mut s = s.borrow_mut();
            let s = s.as_mut()?;
            let already = s.quitting;
            s.quitting = true;
            Some((
                std::mem::take(&mut s.hooks),
                s.broadcast_hwnd,
                s.pids.clone(),
                already,
            ))
        })
        .unwrap_or_default();
    if already {
        restore::exit_now(0);
    }
    tracing::info!("exiting ({req:?})");

    // Normal exit notice: the watchdog stops watching (SUP-31).
    ipc::send(WATCHDOG_CLASS, &Message::Quit, 1000);

    if req == ExitRequest::Restart {
        match std::env::current_exe().and_then(|exe| {
            Command::new(exe)
                .args(["--replace", &std::process::id().to_string()])
                .spawn()
        }) {
            Ok(child) => tracing::info!("started new supervisor (pid {})", child.id()),
            Err(e) => tracing::error!("cannot start new supervisor: {e}"),
        }
    }

    // Step 1: stop components and hooks.
    let quit = if req == ExitRequest::Restart {
        Message::QuitForRestart
    } else {
        Message::Quit
    };
    for c in components() {
        ipc::send(&component_class(c.executable_stem()), &quit, 2000);
    }
    for h in hooks {
        // SAFETY: hooks we installed.
        unsafe {
            let _ = UnhookWinEvent(h);
        }
    }
    // SAFETY: our own hot key.
    unsafe {
        let _ = UnregisterHotKey(Some(broadcast), HOTKEY_QUIT);
    }
    let deadline = now_ms() + 5000;
    while now_ms() < deadline
        && components().any(|c| ipc::find(&component_class(c.executable_stem())).is_some())
    {
        std::thread::sleep(Duration::from_millis(100));
    }
    for (component, pid) in pids {
        if !instance::wait_for_exit(pid, 0) {
            tracing::warn!("{component} did not exit; ending it");
            terminate(pid);
        }
    }

    restore::restore(if req == ExitRequest::Restart {
        Mode::Restart
    } else {
        Mode::Exit
    });
    restore::exit_now(0)
}

pub(crate) fn terminate(pid: u32) {
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    // SAFETY: handle closed by OwnedHandle.
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
            let h = mindoms_common::win::OwnedHandle(h);
            let _ = TerminateProcess(h.0, 1);
        }
    }
}

// ---- Window procedure and hooks ----------------------------------------------------------

unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_COPYDATA => {
            // SAFETY: we are handling WM_COPYDATA right now.
            let Some(msg) = (unsafe { ipc::decode_copydata(l) }) else {
                return LRESULT(0);
            };
            if let Some(Some(req)) = with(|s| s.handle(msg)) {
                // Reply first so the sender is not left waiting, then exit.
                post_exit(req);
            }
            LRESULT(1)
        }
        WM_HOTKEY if w.0 as i32 == HOTKEY_QUIT => {
            post_exit(ExitRequest::Exit);
            LRESULT(0)
        }
        WM_TIMER if w.0 == TIMER_SLIDE => {
            with(|s| s.step_slides());
            LRESULT(0)
        }
        WM_SETTINGCHANGE if w.0 == SPI_SETWORKAREA.0 as usize => {
            // TBW-12: someone changed the work area; answer at once, at most 8 times a second.
            with(|s| {
                if !s.quitting && s.throttle.allow(now_ms()) {
                    s.apply_work_areas();
                }
            });
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            with(|s| {
                s.last_tick_ms = 0;
                s.tick();
            });
            LRESULT(0)
        }
        WM_QUERYENDSESSION => LRESULT(1),
        WM_ENDSESSION => {
            if w.0 != 0 {
                tracing::info!("Windows session ending");
                ipc::send(WATCHDOG_CLASS, &Message::Quit, 500);
                restore::restore(Mode::SessionEnd);
                restore::exit_now(0);
            }
            LRESULT(0)
        }
        _ => {
            if m != 0 && with(|s| s.taskbar_created == m) == Some(true) {
                // Explorer (re)created its taskbar: hide it now (TBW-01b).
                system::hide_taskbars();
                return LRESULT(0);
            }
            // SAFETY: unhandled messages go to the default procedure.
            unsafe { msgloop::default_proc(h, m, w, l) }
        }
    }
}

const WM_APP_EXIT: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 1;

fn post_exit(req: ExitRequest) {
    use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
    if let Some(h) = with(|s| s.broadcast_hwnd) {
        // SAFETY: posting to our own window.
        unsafe {
            let _ = PostMessageW(
                Some(h),
                WM_APP_EXIT,
                WPARAM(usize::from(req == ExitRequest::Restart)),
                LPARAM(0),
            );
        }
    }
}

unsafe extern "system" fn broadcast_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == WM_APP_EXIT {
        begin_exit(if w.0 == 1 {
            ExitRequest::Restart
        } else {
            ExitRequest::Exit
        });
    }
    // SAFETY: same contract.
    unsafe { wndproc(h, m, w, l) }
}

const OBJID_WINDOW: i32 = 0;
const CHILDID_SELF: i32 = 0;

unsafe extern "system" fn win_event(
    _: HWINEVENTHOOK,
    event: u32,
    h: HWND,
    id_object: i32,
    id_child: i32,
    _: u32,
    _: u32,
) {
    if h.0.is_null() || id_object != OBJID_WINDOW || id_child != CHILDID_SELF {
        return;
    }
    match event {
        EVENT_OBJECT_SHOW => {
            if system::hide_if_taskbar(h) {
                return;
            }
            if is_app(h) {
                with(|s| s.keep_window_inside(h));
            }
        }
        EVENT_OBJECT_LOCATIONCHANGE => {
            // TBW-20 pitfall: only the foreground window's own moves matter.
            if is_fg(h) {
                with(|s| s.check_full_screen());
            }
        }
        EVENT_SYSTEM_FOREGROUND => {
            with(|s| s.check_full_screen());
        }
        EVENT_SYSTEM_MOVESIZEEND => {
            with(|s| s.keep_window_inside(h));
        }
        _ => {}
    }
}

fn install_hooks() -> Vec<HWINEVENTHOOK> {
    [
        EVENT_SYSTEM_FOREGROUND,
        EVENT_SYSTEM_MOVESIZEEND,
        EVENT_OBJECT_SHOW,
        EVENT_OBJECT_LOCATIONCHANGE,
    ]
    .into_iter()
    .filter_map(|e| {
        // SAFETY: out-of-context hook; the callback runs on this thread's message loop.
        let h = unsafe {
            SetWinEventHook(
                e,
                e,
                None,
                Some(win_event),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        if h.0.is_null() {
            tracing::warn!("cannot hook event {e:#x}");
            None
        } else {
            Some(h)
        }
    })
    .collect()
}

// ---- Start-up (SUP-01, SUP-02) -----------------------------------------------------------

/// Outbound messages go through one thread so a slow component never blocks the supervisor.
fn spawn_sender() -> Sender<(String, Message)> {
    let (tx, rx) = mpsc::channel::<(String, Message)>();
    std::thread::spawn(move || {
        for (class, msg) in rx {
            ipc::send(&class, &msg, 500);
        }
    });
    tx
}

fn prepare_recovery_state() {
    let path = paths::state_file();
    let mut state = RecoveryState::load(&path);
    if state.running {
        tracing::warn!("the previous run did not exit cleanly");
    }
    if let Some(f) = state.last_failure.take() {
        tracing::warn!(
            "last run stopped restarting a component ({f}); see the logs in {}",
            paths::log_dir().display()
        );
    }
    // SUP-02 step 1: remember the primary work area, unless a previous run already did (after
    // a crash the current value is our own).
    if state.primary_work_area.is_none() {
        state.primary_work_area = system::monitors()
            .into_iter()
            .find(|m| m.primary)
            .map(|m| m.work);
    }
    // TBW-02.
    let plan = plan_start(system::read_mm_taskbar(), state.mm_taskbar);
    if plan.record.is_some() {
        state.mm_taskbar = plan.record;
    }
    state.running = true;
    if let Err(e) = state.save(&path) {
        tracing::error!("cannot save {}: {e}", path.display());
    }
    if plan.write_off {
        if system::write_mm_taskbar(Some(0)) {
            // Background thread with timeout (TBW-02 step 3, SUP-05).
            drop(system::notify_tray_settings());
        } else {
            tracing::warn!("cannot turn off the multi-monitor taskbar setting");
        }
    }
}

fn start_watchdog() -> std::io::Result<u32> {
    let exe = std::env::current_exe()?;
    let child = Command::new(exe)
        .args(["--watchdog", &std::process::id().to_string()])
        .spawn()?;
    Ok(child.id())
}

/// Supervisor entry point. `replace` is the process id of the supervisor being replaced by a
/// restart (SUP-30).
pub fn run(replace: Option<u32>) -> ExitCode {
    let _lock = match replace {
        Some(old) => {
            if !instance::wait_for_exit(old, 20_000) {
                tracing::warn!("old supervisor (pid {old}) still running after 20 s");
            }
            match instance::acquire(60_000) {
                Some(l) => l,
                None => {
                    tracing::error!("single-instance lock still held after 60 s; giving up");
                    return ExitCode::FAILURE;
                }
            }
        }
        None => match instance::acquire(0) {
            Some(l) => l,
            None => {
                tracing::info!("Mindoms is already running");
                return ExitCode::SUCCESS;
            }
        },
    };
    mindoms_common::crash::install("mindoms-shell", Some(restore::on_crash));

    let settings_path = paths::settings_file();
    let settings = settings_io::load(&settings_path);

    msgloop::register_class(SHELL_CLASS, Some(wndproc));
    msgloop::register_class(BROADCAST_CLASS, Some(broadcast_proc));
    let msg_hwnd = msgloop::create_hidden(SHELL_CLASS, Hidden::MessageOnly);
    let broadcast_hwnd = msgloop::create_hidden(BROADCAST_CLASS, Hidden::TopLevel);
    let (Ok(_msg_hwnd), Ok(broadcast_hwnd)) = (msg_hwnd, broadcast_hwnd) else {
        tracing::error!("cannot create supervisor windows");
        return ExitCode::FAILURE;
    };

    prepare_recovery_state();

    let out = spawn_sender();
    {
        let out = out.clone();
        settings_io::watch(settings_path.clone(), move || {
            for c in components() {
                let _ = out.send((
                    component_class(c.executable_stem()),
                    Message::SettingsChanged {
                        generation: now_ms(),
                    },
                ));
            }
        });
    }

    let taskbar_created = {
        let name = WideString::new("TaskbarCreated");
        // SAFETY: valid string.
        unsafe { RegisterWindowMessageW(name.as_pcwstr()) }
    };

    STATE.with(|s| {
        *s.borrow_mut() = Some(Supervisor {
            broadcast_hwnd,
            out,
            reservations: HashMap::new(),
            throttle: ReapplyThrottle::default(),
            full_screen: HashMap::new(),
            slides: Vec::new(),
            ready: HashSet::new(),
            pids: HashMap::new(),
            started_ms: now_ms(),
            startup_logged: false,
            last_tick_ms: 0,
            quitting: false,
            hooks: Vec::new(),
            taskbar_created,
            settings,
            writer: SettingsWriter::spawn(settings_path),
        })
    });

    // SUP-02 steps 2–3: the watchdog starts and watches the components.
    match start_watchdog() {
        Ok(pid) => tracing::info!("watchdog started (pid {pid})"),
        Err(e) => {
            tracing::error!("cannot start the watchdog: {e}");
            restore::restore(Mode::Exit);
            return ExitCode::FAILURE;
        }
    }

    // Step 4: hide taskbars now and whenever they reappear (TBW-01).
    system::hide_taskbars();
    let hooks = install_hooks();
    with(|s| s.hooks = hooks);

    // Step 5: Ctrl+Alt+Shift+F12 (SUP-31).
    // SAFETY: hot key on our own window.
    let hot = unsafe {
        RegisterHotKey(
            Some(broadcast_hwnd),
            HOTKEY_QUIT,
            MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT,
            u32::from(VK_F12.0),
        )
    };
    if let Err(e) = hot {
        tracing::warn!("cannot register Ctrl+Alt+Shift+F12: {e}");
    }

    msgloop::run(None, || {
        with(|s| s.tick());
    });
    begin_exit(ExitRequest::Exit)
}
