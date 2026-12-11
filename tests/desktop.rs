//! Windows 桌面验收：在隔离端口验证真实窗口和内置服务的生命周期。
use std::{
    net::TcpListener,
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::HSTRING,
    Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
    },
};

struct Instance(Child);
impl Drop for Instance {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}
fn wait_for<T>(mut read: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        if let Some(result) = read() {
            return result;
        }
        assert!(Instant::now() < deadline, "窗口或进程未在时限内就绪");
        thread::sleep(Duration::from_millis(100));
    }
}

#[test]
#[ignore = "需要交互式 Windows 桌面和 WebView2 Runtime"]
fn shows_reuses_and_closes_shop_window() {
    let probe = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = probe.local_addr().unwrap();
    drop(probe);
    let port = addr.port();
    let launch = || {
        Instance(
            Command::new(env!("CARGO_BIN_EXE_lol-essence-shop"))
                .arg("--no-elevate")
                .env("LOL_STORE_PORT", port.to_string())
                .spawn()
                .unwrap(),
        )
    };
    let mut first = launch();
    let class = HSTRING::from(format!("LoLEssenceShop.Desktop.{port}"));
    let window = wait_for(|| unsafe {
        let hwnd = FindWindowW(&class, None).ok()?;
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        (pid == first.0.id() && IsWindowVisible(hwnd).as_bool()).then_some(hwnd)
    });
    let mut second = launch();
    assert!(wait_for(|| second.0.try_wait().unwrap()).success());
    assert_eq!(unsafe { FindWindowW(&class, None).unwrap() }, window);
    unsafe {
        PostMessageW(
            Some(window),
            WM_CLOSE,
            Default::default(),
            Default::default(),
        )
        .unwrap();
    }
    assert!(wait_for(|| first.0.try_wait().unwrap()).success());
    assert!(TcpListener::bind(addr).is_ok());
}
