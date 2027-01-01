//! The tray helper that keeps the weather current while the app is closed.
use super::*;
use std::{
    sync::{Arc, mpsc},
    thread,
};

const MUTEX: &str = "Local\\WallpaperCreatorWeather";
const STOP: &str = "Local\\WallpaperCreatorWeatherStop";
const REFRESH: &str = "Local\\WallpaperCreatorWeatherRefresh";

#[derive(Clone, Copy, PartialEq)]
enum Ask {
    Refresh,
    Stop,
}

/// Keeps the wallpapers in step until told to stop, then restores them.
fn work(asks: &mpsc::Receiver<Ask>, tip: impl Fn(&str)) {
    let cancel = AtomicBool::new(false);
    let Some(engine) = std::env::current_exe()
        .ok()
        .and_then(|exe| crate::engine::find(exe.parent()?))
    else {
        report(&tip, "Wallpaper Engine was not found.", true);
        return;
    };
    let mut weather: Option<Conditions> = None;
    let mut due = 0;
    let mut shown = None;
    let mut retry = 0;
    loop {
        let time = now();
        if time >= due {
            let config = config();
            let result = config
                .place
                .as_ref()
                .context("Choose a place first.")
                .and_then(|place| Ok((place.name.clone(), conditions(place, &cancel)?)));
            match result {
                Ok((name, found)) => {
                    weather = Some(found);
                    shown = None;
                    due = time + MINUTES * 60;
                    report(&tip, &format!("{} · {name}", found.label()), false);
                }
                Err(error) => {
                    // Keep the last weather and try again soon.
                    due = time + 120;
                    report(&tip, &format!("{error:#}"), true);
                }
            }
        }
        // Wallpaper Engine saves this file when another wallpaper is chosen.
        let changed = fs::metadata(engine.join("config.json"))
            .and_then(|data| data.modified())
            .ok();
        if let Some(found) = weather
            && changed != shown
            && time >= retry
        {
            match apply(&engine, found, &cancel) {
                // Sending settings makes Wallpaper Engine save the file again.
                Ok(_) => {
                    thread::sleep(Duration::from_secs(2));
                    shown = fs::metadata(engine.join("config.json"))
                        .and_then(|data| data.modified())
                        .ok();
                }
                // Most likely Wallpaper Engine is closed. Try again in a minute.
                Err(_) => retry = time + 60,
            }
        }
        match asks.recv_timeout(Duration::from_secs(5)) {
            Ok(Ask::Refresh) => due = 0,
            Ok(Ask::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
    if let Err(error) = restore(&engine, &cancel) {
        support::log("WEATHER", &format!("Could not restore settings: {error:#}"));
    }
    report(&tip, "Live weather is off.", false);
}

fn report(tip: &impl Fn(&str), text: &str, error: bool) {
    tip(text);
    let _ = write("status.json", &Status { checked: now(), text: text.into(), error });
}

#[cfg(not(windows))]
pub fn serve() -> Result<()> {
    anyhow::bail!("Live weather needs Windows.")
}
#[cfg(not(windows))]
pub fn running() -> bool {
    false
}
#[cfg(not(windows))]
pub fn stop() -> bool {
    false
}
#[cfg(not(windows))]
pub fn refresh() -> bool {
    false
}

#[cfg(windows)]
pub use tray::{refresh, running, serve, stop};

/// Starts the helper, or asks a running one to read the place again.
pub fn start() -> Result<()> {
    if !refresh() {
        media::command(std::env::current_exe()?)
            .arg("--weather-service")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .context("Live weather could not start.")?;
    }
    Ok(())
}

/// Stops the helper for good and waits until the wallpapers have their own settings back.
pub fn turn_off() -> Result<()> {
    start_with_windows(false)?;
    stop();
    for _ in 0..120 {
        if !running() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(250));
    }
    anyhow::bail!("Live weather did not stop.")
}

#[cfg(windows)]
mod tray {
    use super::*;
    use std::{cell::RefCell, mem::size_of, ptr::{null, null_mut}};
    use windows_sys::Win32::{
        Foundation::{
            CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT,
            WAIT_OBJECT_0, WPARAM,
        },
        System::{
            LibraryLoader::GetModuleHandleW,
            Threading::{
                CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, MUTEX_ALL_ACCESS, OpenEventW,
                OpenMutexW, SetEvent, WaitForSingleObject,
            },
        },
        UI::{
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
                Shell_NotifyIconW,
            },
            WindowsAndMessaging::*,
        },
    };

    const TRAY: u32 = WM_APP + 1;
    const TIP: u32 = WM_APP + 2;
    const DONE: u32 = WM_APP + 3;

    thread_local! {
        static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    }

    struct State {
        asks: mpsc::Sender<Ask>,
        tip: Arc<std::sync::Mutex<String>>,
        icon: NOTIFYICONDATAW,
        taskbar_created: u32,
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    fn signal(name: &str) -> bool {
        // SAFETY: the name is null terminated and the handle is closed once.
        unsafe {
            let event = OpenEventW(EVENT_MODIFY_STATE, 0, wide(name).as_ptr());
            if event.is_null() {
                return false;
            }
            let sent = SetEvent(event) != 0;
            CloseHandle(event);
            sent
        }
    }

    pub fn running() -> bool {
        // SAFETY: the name is null terminated and the handle is closed once.
        unsafe {
            let mutex = OpenMutexW(MUTEX_ALL_ACCESS, 0, wide(MUTEX).as_ptr());
            if mutex.is_null() {
                return false;
            }
            CloseHandle(mutex);
            true
        }
    }

    pub fn stop() -> bool {
        signal(STOP)
    }

    pub fn refresh() -> bool {
        signal(REFRESH)
    }

    fn set_tip(icon: &mut NOTIFYICONDATAW, text: &str) {
        icon.szTip = [0; 128];
        let text = format!("Live weather\n{text}");
        for (slot, unit) in icon.szTip[..127].iter_mut().zip(text.encode_utf16()) {
            *slot = unit;
        }
    }

    unsafe extern "system" fn window(
        window: HWND,
        message: u32,
        first: WPARAM,
        second: LPARAM,
    ) -> LRESULT {
        let handled = STATE.with(|state| {
            let mut state = state.try_borrow_mut().ok()?;
            let state = state.as_mut()?;
            match message {
                TIP => {
                    let text = state.tip.lock().map(|text| text.clone()).unwrap_or_default();
                    set_tip(&mut state.icon, &text);
                    // SAFETY: the icon data is fully initialized and sized.
                    unsafe { Shell_NotifyIconW(NIM_MODIFY, &state.icon) };
                    Some(None)
                }
                TRAY if matches!(second as u32, WM_RBUTTONUP | WM_LBUTTONUP | WM_CONTEXTMENU) => {
                    Some(Some(state.asks.clone()))
                }
                _ if message == state.taskbar_created => {
                    // Explorer restarted and lost its icons.
                    // SAFETY: as above.
                    unsafe { Shell_NotifyIconW(NIM_ADD, &state.icon) };
                    Some(None)
                }
                _ => None,
            }
        });
        match handled {
            Some(Some(asks)) => {
                // The menu runs its own message loop, so the state is free here.
                menu(window, &asks);
                0
            }
            Some(None) => 0,
            None if message == DONE => {
                // SAFETY: plain calls on the thread that owns the window.
                unsafe { PostQuitMessage(0) };
                0
            }
            // SAFETY: forwards the original arguments.
            None => unsafe { DefWindowProcW(window, message, first, second) },
        }
    }

    fn menu(window: HWND, asks: &mpsc::Sender<Ask>) {
        // SAFETY: every handle comes from the calls right here and is checked or destroyed.
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return;
            }
            for (id, text) in [
                (1, "Update now"),
                (2, "Open Wallpaper Creator"),
                (3, "Turn off live weather"),
            ] {
                AppendMenuW(menu, MF_STRING, id, wide(text).as_ptr());
            }
            let mut point = POINT { x: 0, y: 0 };
            GetCursorPos(&mut point);
            // Without this the menu stays open after a click elsewhere.
            SetForegroundWindow(window);
            let choice = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                point.x,
                point.y,
                0,
                window,
                null(),
            );
            DestroyMenu(menu);
            match choice {
                1 => {
                    let _ = asks.send(Ask::Refresh);
                }
                2 => {
                    if let Ok(exe) = std::env::current_exe() {
                        let _ = std::process::Command::new(exe).spawn();
                    }
                }
                3 => {
                    start_with_windows(false).ok();
                    let _ = asks.send(Ask::Stop);
                }
                _ => {}
            }
        }
    }

    /// Runs until the person turns live weather off. Only one copy runs.
    pub fn serve() -> Result<()> {
        // SAFETY: Win32 calls with null terminated names and sized, initialized structures.
        // The handles live until the process ends.
        unsafe {
            CreateMutexW(null(), 0, wide(MUTEX).as_ptr());
            if GetLastError() == ERROR_ALREADY_EXISTS {
                return Ok(());
            }
            let stop = CreateEventW(null(), 0, 0, wide(STOP).as_ptr());
            let refresh = CreateEventW(null(), 0, 0, wide(REFRESH).as_ptr());
            let instance = GetModuleHandleW(null());
            let class = wide("WallpaperCreatorWeather");
            let mut definition: WNDCLASSW = std::mem::zeroed();
            definition.lpfnWndProc = Some(window);
            definition.hInstance = instance;
            definition.lpszClassName = class.as_ptr();
            ensure!(RegisterClassW(&definition) != 0, "Windows refused the tray helper.");
            let owner = CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            ensure!(!owner.is_null(), "Windows refused the tray helper.");
            let mut icon: NOTIFYICONDATAW = std::mem::zeroed();
            icon.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            icon.hWnd = owner;
            icon.uID = 1;
            icon.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            icon.uCallbackMessage = TRAY;
            // The app icon has resource number 1.
            icon.hIcon = LoadIconW(instance, std::ptr::without_provenance(1));
            set_tip(&mut icon, "Checking the weather");
            Shell_NotifyIconW(NIM_ADD, &icon);
            let (asks, received) = mpsc::channel();
            let tip = Arc::new(std::sync::Mutex::new(String::new()));
            STATE.with(|state| {
                *state.borrow_mut() = Some(State {
                    asks: asks.clone(),
                    tip: tip.clone(),
                    icon,
                    taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
                });
            });
            let address = owner as usize;
            let worker = thread::spawn(move || {
                work(&received, |text| {
                    if let Ok(mut tip) = tip.lock() {
                        *tip = text.to_owned();
                    }
                    PostMessageW(address as HWND, TIP, 0, 0);
                });
                PostMessageW(address as HWND, DONE, 0, 0);
            });
            SetTimer(owner, 1, 500, None);
            let mut message: MSG = std::mem::zeroed();
            while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                if message.message == WM_TIMER {
                    if WaitForSingleObject(stop, 0) == WAIT_OBJECT_0 {
                        let _ = asks.send(Ask::Stop);
                    }
                    if WaitForSingleObject(refresh, 0) == WAIT_OBJECT_0 {
                        let _ = asks.send(Ask::Refresh);
                    }
                }
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            Shell_NotifyIconW(NIM_DELETE, &icon);
            let _ = worker.join();
        }
        Ok(())
    }
}

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "Wallpaper Creator weather";

#[cfg(windows)]
pub fn starts_with_windows() -> bool {
    winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(RUN)
        .and_then(|key| key.get_value::<String, _>(RUN_NAME))
        .is_ok()
}

#[cfg(windows)]
pub fn start_with_windows(on: bool) -> Result<()> {
    let (key, _) =
        winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).create_subkey(RUN)?;
    if on {
        let exe = std::env::current_exe()?;
        key.set_value(RUN_NAME, &format!("\"{}\" --weather-service", exe.display()))?;
    } else if starts_with_windows() {
        key.delete_value(RUN_NAME)?;
    }
    Ok(())
}
