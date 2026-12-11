#![cfg_attr(not(test), windows_subsystem = "windows")]

mod catalog;
mod checkout;
mod client;
mod desktop;
mod service;
#[cfg(test)]
mod tests;
mod types;

use serde_json::{json, Value};
use service::Service;
use std::{
    env,
    io::{Cursor, ErrorKind, Read},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tiny_http::{Header, Method, Request, Response, Server};
use types::{Error, Order, Result};

type Reply = Response<Cursor<Vec<u8>>>;
fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name, value).unwrap()
}
fn response(bytes: Vec<u8>, mime: &str) -> Reply {
    Response::from_data(bytes).with_header(header("Content-Type",mime))
        .with_header(header("Cache-Control","no-store")).with_header(header("X-Content-Type-Options","nosniff"))
        .with_header(header("Content-Security-Policy","default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"))
}
fn json_response(data: Value) -> Reply {
    response(
        data.to_string().into_bytes(),
        "application/json; charset=utf-8",
    )
}
fn has_header(req: &Request, name: &str, value: &str) -> bool {
    let mut headers = req
        .headers()
        .iter()
        .filter(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name));
    headers.next().is_some_and(|h| h.value.as_str() == value) && headers.next().is_none()
}
fn route(app: &Service, req: &mut Request, host: &str, origin: &str) -> Result<Reply> {
    if !has_header(req, "Host", host) {
        return Err(Error::new(403, "地址无效。"));
    }
    let target = req.url().to_owned();
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    if req.method() == &Method::Get {
        let asset: Option<(&[u8], &str)> = match path {
            "/" => Some((
                include_bytes!("../web/index.html"),
                "text/html; charset=utf-8",
            )),
            "/app.js" => Some((
                include_bytes!("../web/app.js"),
                "text/javascript; charset=utf-8",
            )),
            "/batch.mjs" => Some((
                include_bytes!("../web/batch.mjs"),
                "text/javascript; charset=utf-8",
            )),
            "/webview2-license.txt" => Some((
                include_bytes!("../vendor/webview2/LICENSE.txt"),
                "text/plain; charset=utf-8",
            )),
            "/webview2-notice.txt" => Some((
                include_bytes!("../vendor/webview2/NOTICE.txt"),
                "text/plain; charset=utf-8",
            )),
            "/style.css" => Some((
                include_bytes!("../web/style.css"),
                "text/css; charset=utf-8",
            )),
            _ => None,
        };
        if let Some((bytes, mime)) = asset {
            return Ok(response(bytes.to_vec(), mime));
        }
        if path == "/api/health" {
            return Ok(json_response(
                json!({"app":"lol-essence-shop","implementation":"rust"}),
            ));
        }
        if path == "/api/shop" {
            return Ok(json_response(
                app.shop(query.split('&').any(|p| p == "syncOwnership=1"))?,
            ));
        }
        if let Some(key) = path.strip_prefix("/art/") {
            let (mime, b) = app.picture(key)?;
            return Ok(response(b, mime));
        }
    }
    if req.method() == &Method::Post
        && matches!(path, "/api/buy" | "/api/quote" | "/api/show-client")
    {
        if !has_header(req, "Origin", origin)
            || !has_header(req, "Content-Type", "application/json")
        {
            return Err(Error::new(403, "购买只能从本机商店页面发起。"));
        }
        let mut b = Vec::new();
        req.as_reader()
            .take(1025)
            .read_to_end(&mut b)
            .map_err(|_| Error::new(400, "读取订单失败。"))?;
        if b.len() > 1024 {
            return Err(Error::new(413, "请求过大。"));
        }
        if path == "/api/show-client" {
            serde_json::from_slice::<Value>(&b).map_err(|_| Error::new(400, "格式错误。"))?;
            return Ok(json_response(app.show()?));
        }
        let order: Order =
            serde_json::from_slice(&b).map_err(|_| Error::new(400, "订单格式错误。"))?;
        return Ok(json_response(app.checkout(&order, path == "/api/buy")?));
    }
    Err(Error::new(404, "页面不存在。"))
}
fn run(headless: bool) -> std::result::Result<(), String> {
    let port = env::args()
        .find_map(|arg| arg.strip_prefix("--desktop-port=").map(str::to_owned))
        .or_else(|| env::var("LOL_STORE_PORT").ok())
        .unwrap_or_else(|| "17681".into())
        .parse::<u16>()
        .ok()
        .filter(|p| *p > 0)
        .ok_or("商店端口无效。")?;
    let host = format!("127.0.0.1:{port}");
    let origin = format!("http://{host}");
    let listener = match std::net::TcpListener::bind(&host) {
        Ok(l) => l,
        Err(e) if e.kind() == ErrorKind::AddrInUse => {
            let existing = reqwest::blocking::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(2))
                .build()
                .ok()
                .and_then(|c| {
                    c.get(format!("{origin}/api/health"))
                        .send()
                        .ok()?
                        .json::<Value>()
                        .ok()
                });
            if existing
                .is_some_and(|j| j["app"] == "lol-essence-shop" && j["implementation"] == "rust")
            {
                if !headless && !desktop::activate(port) {
                    return Err(
                        "商店端口已由无窗口服务或旧版占用。请先关闭旧服务，再启动桌面版。".into(),
                    );
                }
                return Ok(());
            }
            return Err(format!("端口 {port} 已被其他程序使用。"));
        }
        Err(e) => return Err(format!("无法启动本地服务：{e}")),
    };
    if !headless && !env::args().any(|v| v == "--no-elevate") && !desktop::is_admin() {
        let probe = client::Network::new().map_err(|e| e.message)?;
        if probe.needs_admin_at_start() {
            // The new process must be able to bind the same port as soon as UAC returns.
            drop(listener);
            return desktop::relaunch_with_consent(port);
        }
    }
    let server = Server::from_listener(listener, None).map_err(|e| e.to_string())?;
    let app = Service::new().map_err(|e| e.message)?;
    let stopping = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..6 {
            let server = &server;
            let app = &app;
            let host = &host;
            let origin = &origin;
            let stopping = &stopping;
            scope.spawn(move || {
                while !stopping.load(Ordering::Acquire) {
                    let mut req = match server.recv_timeout(Duration::from_millis(150)) {
                        Ok(Some(req)) => req,
                        Ok(None) => continue,
                        Err(_) => break,
                    };
                    let reply = route(app, &mut req, host, origin).unwrap_or_else(|e| {
                        json_response(json!({"message":e.message,"uncertain":e.uncertain}))
                            .with_status_code(e.status)
                    });
                    let _ = req.respond(reply);
                }
            });
        }
        if headless {
            // The scoped service threads own the lifetime in API-only mode.
            Ok(())
        } else {
            let result = desktop::show(port, &origin);
            stopping.store(true, Ordering::Release);
            result
        }
    })
}
fn main() {
    let headless = env::args().any(|arg| arg == "--no-browser" || arg == "--headless");
    if let Err(e) = run(headless) {
        eprintln!("{e}");
        if !headless {
            desktop::show_error(&e);
        }
        std::process::exit(1)
    }
}
