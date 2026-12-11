use std::{
    cell::RefCell,
    env, fs,
    fs::OpenOptions,
    io::{ErrorKind, Read, Write},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    ptr,
    sync::mpsc,
};
use webview2_com::{
    CoTaskMemPWSTR, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, Microsoft::Web::WebView2::Win32::*,
    NavigationStartingEventHandler, NewWindowRequestedEventHandler,
};
use windows::{
    core::{s, w, Interface, HRESULT, HSTRING, PWSTR},
    Win32::{
        Foundation::{E_POINTER, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM},
        System::{
            Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
            LibraryLoader::{
                GetModuleHandleW, GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
            },
        },
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
};

const TITLE: &str = "英雄联盟精粹商店";
pub fn is_admin() -> bool {
    unsafe { windows::Win32::UI::Shell::IsUserAnAdmin().as_bool() }
}

pub fn relaunch_with_consent(port: u16) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_CANCELLED;
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW};

    let exe = env::current_exe().map_err(|e| format!("无法定位商店程序：{e}"))?;
    let file = HSTRING::from(exe.as_os_str());
    let args = HSTRING::from(format!("--no-elevate --desktop-port={port}"));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(|e| e.to_string())?;
        let result = ShellExecuteExW(&mut info);
        CoUninitialize();
        match result {
            Ok(()) => Ok(()),
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Ok(()),
            Err(e) => Err(format!("Windows 未能以管理员身份启动商店：{e}")),
        }
    }
}
const LOADER: &[u8] = include_bytes!("../vendor/webview2/WebView2Loader.dll");
thread_local! {
    static CONTROLLER: RefCell<Option<ICoreWebView2Controller>> = const { RefCell::new(None) };
}

fn class_name(port: u16) -> HSTRING {
    HSTRING::from(format!("LoLEssenceShop.Desktop.{port}"))
}

pub fn show_error(message: &str) {
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(message),
            &HSTRING::from(TITLE),
            MB_OK | MB_ICONERROR,
        );
    }
}

pub fn activate(port: u16) -> bool {
    // A second click can arrive between binding the listener and creating the window.
    for _ in 0..20 {
        if let Ok(hwnd) = unsafe { FindWindowW(&class_name(port), None) } {
            unsafe {
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
                let _ = SetForegroundWindow(hwnd);
            }
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    false
}

fn resize(hwnd: HWND, controller: &ICoreWebView2Controller) {
    let mut bounds = RECT::default();
    unsafe {
        if GetClientRect(hwnd, &mut bounds).is_ok() {
            let _ = controller.SetBounds(bounds);
        }
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // Clone the COM reference before calling WebView2: a call can dispatch nested window messages.
    let current = || CONTROLLER.with(|slot| slot.borrow().clone());
    match msg {
        WM_SIZE => {
            if let Some(c) = current() {
                resize(hwnd, &c);
            }
        }
        WM_MOVE => {
            if let Some(c) = current() {
                let _ = c.NotifyParentWindowPositionChanged();
            }
        }
        WM_SETFOCUS => {
            if let Some(c) = current() {
                let _ = c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
            }
        }
        WM_DPICHANGED if lp.0 != 0 => {
            let r = &*(lp.0 as *const RECT);
            let _ = SetWindowPos(
                hwnd,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        WM_DESTROY => {
            let controller = CONTROLLER.with(|slot| slot.borrow_mut().take());
            if let Some(c) = controller {
                let _ = c.Close();
            }
            PostQuitMessage(0);
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}

// The GNU build embeds Microsoft's signed x64 loader. Load only those exact bytes,
// by absolute path, keeping the file locked against replacement during loading.
fn load_runtime(
    dir: &Path,
) -> Result<windows::Win32::Foundation::HMODULE, Box<dyn std::error::Error>> {
    let path = dir.join("WebView2Loader-1.0.3800.47.dll");
    match OpenOptions::new().write(true).create_new(true).open(&path) {
        Ok(mut file) => file.write_all(LOADER)?,
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    let mut file = OpenOptions::new().read(true).share_mode(1).open(&path)?;
    let mut contents = Vec::new();
    (&mut file)
        .take(LOADER.len() as u64 + 1)
        .read_to_end(&mut contents)?;
    if contents != LOADER {
        return Err("本地 WebView2 加载器与内置版本不匹配。".into());
    }
    let module = unsafe {
        LoadLibraryExW(
            &HSTRING::from(path.as_os_str()),
            None,
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        )?
    };
    Ok(module)
}

fn embed(hwnd: HWND, origin: &str, dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let module = load_runtime(dir)?;
    // Official CreateCoreWebView2EnvironmentWithOptions ABI. Keep the loader mapped
    // for the process lifetime while WebView2 owns its asynchronous callbacks.
    type CreateEnvironment = unsafe extern "system" fn(
        *const u16,
        *const u16,
        *mut std::ffi::c_void,
        *mut std::ffi::c_void,
    ) -> HRESULT;
    let create: CreateEnvironment = unsafe {
        std::mem::transmute(
            GetProcAddress(module, s!("CreateCoreWebView2EnvironmentWithOptions"))
                .ok_or("WebView2 加载器缺少入口。")?,
        )
    };
    let profile = HSTRING::from(dir.join("WebView2").as_os_str());
    let (tx, rx) = mpsc::channel();
    CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe {
            create(
                ptr::null(),
                profile.as_ptr(),
                ptr::null_mut(),
                handler.as_raw(),
            )
            .ok()?;
            Ok(())
        }),
        Box::new(move |hr, env| {
            let _ =
                tx.send(hr.and_then(|_| env.ok_or_else(|| windows::core::Error::from(E_POINTER))));
            Ok(())
        }),
    )?;
    let environment = rx.recv()??;
    let (tx, rx) = mpsc::channel();
    CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe {
            Ok(environment.CreateCoreWebView2Controller(hwnd, &handler)?)
        }),
        Box::new(move |hr, controller| {
            let _ = tx.send(
                hr.and_then(|_| controller.ok_or_else(|| windows::core::Error::from(E_POINTER))),
            );
            Ok(())
        }),
    )?;
    let controller = rx.recv()??;
    let home = format!("{origin}/");
    let allowed = home.clone();
    unsafe {
        let view = controller.CoreWebView2()?;
        let settings = view.Settings()?;
        settings.SetAreDevToolsEnabled(false)?;
        settings.SetAreDefaultContextMenusEnabled(false)?;
        let mut token = 0;
        view.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let mut raw = PWSTR::null();
                    args.Uri(&mut raw)?;
                    let uri = CoTaskMemPWSTR::from(raw).to_string();
                    if uri != allowed {
                        args.SetCancel(true)?;
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        view.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    args.SetHandled(true)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        resize(hwnd, &controller);
        controller.SetIsVisible(true)?;
        view.Navigate(&HSTRING::from(home))?;
        CONTROLLER.with(|slot| slot.replace(Some(controller)));
    }
    Ok(())
}

pub fn show(port: u16, origin: &str) -> Result<(), String> {
    let dir = PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("无法定位当前用户的应用数据目录。")?)
        .join("LoLEssenceShop");
    fs::create_dir_all(&dir).map_err(|e| format!("无法创建商店数据目录：{e}"))?;
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(|e| e.to_string())?;
        let result = run_window(port, origin, &dir);
        CoUninitialize();
        result
    }
}

unsafe fn run_window(port: u16, origin: &str, dir: &Path) -> Result<(), String> {
    let class = class_name(port);
    let instance = HINSTANCE(GetModuleHandleW(None).map_err(|e| e.to_string())?.0);
    let wc = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: instance,
        lpszClassName: windows::core::PCWSTR(class.as_ptr()),
        hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
        ..Default::default()
    };
    if RegisterClassW(&wc) == 0 {
        return Err("无法注册商店窗口。".into());
    }
    let hwnd = CreateWindowExW(
        Default::default(),
        &class,
        w!("英雄联盟精粹商店"),
        WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        1180.min(GetSystemMetrics(SM_CXSCREEN)),
        800.min(GetSystemMetrics(SM_CYSCREEN)),
        None,
        None,
        Some(instance),
        None,
    )
    .map_err(|e| e.to_string())?;
    if let Err(e) = embed(hwnd, origin, dir) {
        let _ = DestroyWindow(hwnd);
        return Err(format!("商店窗口初始化失败，请检查 Microsoft Edge WebView2 运行时是否已安装，以及本地应用数据目录是否可写。\n\n{e}"));
    }
    let _ = ShowWindow(hwnd, SW_SHOW);
    let _ = SetForegroundWindow(hwnd);
    let mut msg = MSG::default();
    loop {
        match GetMessageW(&mut msg, None, 0, 0).0 {
            0 => return Ok(()),
            -1 => return Err("窗口消息循环异常终止。".into()),
            _ => {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}
