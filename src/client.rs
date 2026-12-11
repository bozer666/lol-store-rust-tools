use crate::types::*;
use reqwest::{
    blocking::{Client, RequestBuilder, Response},
    redirect::Policy,
    Url,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::os::windows::process::CommandExt;
use std::{fs, path::PathBuf, process::Command, sync::Mutex, time::Duration};

const LOGIN: &str =
    "请登录英雄联盟并进入大厅后刷新。若游戏比商店晚启动且仍未连接，请关闭商店后重新双击；需要管理员权限时 Windows 会提示授权。";
#[derive(Clone, PartialEq, Eq)]
pub struct Connection {
    port: u16,
    password: String,
}
pub struct Session {
    pub connection: Connection,
    pub account: String,
    pub player: String,
    pub id: Option<u64>,
    pub level: u64,
}
pub struct Network {
    local: Client,
    secure: Client,
    connection: Mutex<Option<Connection>>,
}
fn checked(req: RequestBuilder) -> Result<Response> {
    let response = req
        .send()
        .map_err(|_| Error::new(503, "商城连接失败或超时。"))?;
    if !response.status().is_success() {
        return Err(Error::http(response.status().as_u16()));
    }
    Ok(response)
}
fn decode(response: Response) -> Result<Value> {
    let b = response
        .bytes()
        .map_err(|_| Error::new(502, "未能读取商城响应。"))?;
    if b.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice(&b).map_err(|_| Error::new(502, "商城或客户端返回了无法识别的响应。"))
}
pub fn system_program(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
        .join("System32")
        .join(name)
}
#[derive(Default)]
struct ProcessConnections {
    available: Vec<Connection>,
    hidden: bool,
}

impl ProcessConnections {
    fn needs_admin(&self, usable: impl Fn(&Connection) -> bool) -> bool {
        self.hidden && !self.available.iter().any(usable)
    }

    fn parse(output: &[u8]) -> Self {
        let mut result = Self::default();
        for line in String::from_utf8_lossy(output).lines().map(str::trim) {
            if line == "HIDDEN" {
                result.hidden = true;
            } else if let Some((p, k)) = line.split_once(' ') {
                if let Ok(port) = p.parse::<u16>() {
                    if port != 0 && !k.is_empty() {
                        result.available.push(Connection {
                            port,
                            password: k.into(),
                        });
                    }
                }
            }
        }
        result
    }
}

fn process_connections() -> ProcessConnections {
    // 只读取本机 LOL 客户端提供的 LCU 端口与会话密钥，不记录启动参数。
    let script = r#"$ErrorActionPreference='Stop'
$sid=[Diagnostics.Process]::GetCurrentProcess().SessionId
Get-CimInstance Win32_Process -OperationTimeoutSec 8 -Filter "SessionId=$sid AND (Name='LeagueClientUx.exe' OR Name='LeagueClient.exe')" | ForEach-Object {
  if([string]::IsNullOrEmpty($_.CommandLine)){Write-Output 'HIDDEN';return}
  $p=[regex]::Match([string]$_.CommandLine,'--app-port=(\d+)').Groups[1].Value
  $k=[regex]::Match([string]$_.CommandLine,'--remoting-auth-token=([^\s"]+)').Groups[1].Value
  if($p -and $k){Write-Output ($p+' '+$k)}
}"#;
    let Ok(output) = Command::new(system_program(r"WindowsPowerShell\v1.0\powershell.exe"))
        .creation_flags(0x08000000)
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
    else {
        return ProcessConnections::default();
    };
    ProcessConnections::parse(&output.stdout)
}
fn lock_connection() -> Option<Connection> {
    let path = std::env::var_os("LOL_CLIENT_LOCKFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"D:\英雄联盟\LeagueClient\lockfile"));
    let contents = fs::read_to_string(path).ok()?;
    let fields: Vec<_> = contents.trim().split(':').collect();
    match fields.as_slice() {
        ["LeagueClient", _, port, password, "https"] if !password.is_empty() => Some(Connection {
            port: port.parse().ok()?,
            password: (*password).into(),
        }),
        _ => None,
    }
}
impl Network {
    pub fn needs_admin_at_start(&self) -> bool {
        // Check an authenticated endpoint that is available before a summoner enters the lobby.
        let usable = |c: &Connection| {
            checked(
                self.local_request(c, "/riotclient/region-locale", None)
                    .timeout(Duration::from_secs(2)),
            )
            .is_ok()
        };
        if lock_connection().as_ref().is_some_and(usable) {
            return false;
        }
        let processes = process_connections();
        processes.needs_admin(usable)
    }
    pub fn new() -> Result<Self> {
        let client = || {
            Client::builder()
                .retry(reqwest::retry::never())
                .timeout(Duration::from_secs(15))
                .connect_timeout(Duration::from_secs(5))
                .redirect(Policy::none())
        };
        // 客户端的自签证书仅在固定 127.0.0.1 连接上使用；远端商城始终验证 TLS。
        let build_error = |_| Error::new(503, "无法初始化 Windows HTTPS 服务。");
        Ok(Self {
            local: client()
                .no_proxy()
                .danger_accept_invalid_certs(true)
                .danger_accept_invalid_hostnames(true)
                .build()
                .map_err(build_error)?,
            secure: client().https_only(true).build().map_err(build_error)?,
            connection: Mutex::new(None),
        })
    }
    fn local_request(&self, c: &Connection, path: &str, body: Option<&Value>) -> RequestBuilder {
        let url = format!("https://127.0.0.1:{}{path}", c.port);
        let req = match body {
            Some(data) => self.local.post(url).json(data),
            None => self.local.get(url),
        };
        req.basic_auth("riot", Some(&c.password))
    }
    pub fn lcu(&self, c: &Connection, path: &str, body: Option<&Value>) -> Result<Value> {
        decode(checked(self.local_request(c, path, body))?)
    }
    pub fn image(&self, c: &Connection, path: &str) -> Result<Vec<u8>> {
        checked(self.local_request(c, path, None))?
            .bytes()
            .map(|b| b.to_vec())
            .map_err(|_| Error::new(502, "无法读取预览图。"))
    }
    pub fn session(&self) -> Result<Session> {
        let mut cache = self.connection.lock().unwrap();
        let read = |c: &Connection| self.lcu(c, "/lol-summoner/v1/current-summoner", None);
        let mut active = cache
            .as_ref()
            .and_then(|c| Some((c.clone(), read(c).ok()?)));
        if active.is_none() {
            *cache = None;
            if let Some(c) = lock_connection() {
                if let Ok(p) = read(&c) {
                    active = Some((c, p))
                }
            }
            if active.is_none() {
                active = process_connections()
                    .available
                    .into_iter()
                    .find_map(|c| Some((c.clone(), read(&c).ok()?)))
            }
        }
        let (c, p) = active.ok_or_else(|| Error::new(503, LOGIN))?;
        let puuid = p["puuid"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| Error::new(503, LOGIN))?;
        let account = format!("{:x}", Sha256::digest(format!("{}:{puuid}", c.password)));
        *cache = Some(c.clone());
        let player = p["gameName"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| p["displayName"].as_str().filter(|s| !s.is_empty()))
            .unwrap_or("当前召唤师")
            .to_owned();
        Ok(Session {
            connection: c,
            account,
            player,
            id: p["accountId"]
                .as_u64()
                .or_else(|| text(&p["accountId"]).parse().ok()),
            level: p["summonerLevel"].as_u64().unwrap_or(0),
        })
    }
    pub fn store(&self, s: &Session) -> Result<Store> {
        let base = self.lcu(&s.connection, "/lol-store/v1/getStoreUrl", None)?;
        let url = Url::parse(text(&base)).map_err(|_| Error::new(503, "商城地址无效。"))?;
        let host = url.host_str().unwrap_or_default();
        if url.scheme() != "https"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || !["qq.com", "riotgames.com", "pvp.net", "leagueoflegends.com"]
                .iter()
                .any(|d| host == *d || host.ends_with(&format!(".{d}")))
        {
            return Err(Error::new(503, "客户端没有提供可验证的官方商城地址。"));
        }
        let auth = self.lcu(
            &s.connection,
            "/lol-rso-auth/v1/authorization/access-token",
            None,
        )?;
        let token = auth["token"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| Error::new(503, "商城登录状态已失效。"))?;
        let account =
            s.id.filter(|id| *id > 0)
                .ok_or_else(|| Error::new(503, "无法确认商城账号。"))?;
        Ok(Store {
            base: url.as_str().trim_end_matches('/').into(),
            token: token.into(),
            account,
            client: self.secure.clone(),
        })
    }
}

#[cfg(test)]
mod startup_tests {
    use super::*;

    #[test]
    fn only_request_admin_for_hidden_options_without_a_usable_connection() {
        assert!(!ProcessConnections::parse(b"").needs_admin(|_| false));
        assert!(!ProcessConnections::parse(b"1234 example\r\n").needs_admin(|_| false));
        assert!(ProcessConnections::parse(b"HIDDEN\r\n").needs_admin(|_| false));
        let mixed = ProcessConnections::parse(b"HIDDEN\r\n1234 example\r\n");
        assert!(!mixed.needs_admin(|c| c.port == 1234));
        assert!(mixed.needs_admin(|_| false));
    }

    #[test]
    #[ignore = "本机只读连接诊断，需要运行中的游戏客户端"]
    fn report_current_permissions() {
        let network = Network::new().unwrap();
        println!(
            "当前进程管理员：{}；普通启动探测需要授权：{}；当前权限可读取已登录账号：{}",
            crate::desktop::is_admin(),
            network.needs_admin_at_start(),
            network.session().is_ok()
        );
    }
}
pub struct Store {
    base: String,
    token: String,
    pub account: u64,
    client: Client,
}
impl Store {
    fn call(&self, path: &str, body: Option<&Value>) -> Result<Value> {
        let url = format!("{}/storefront/v3/{path}?language=zh_CN", self.base);
        let builder = match body {
            Some(v) => self.client.post(url).json(v),
            None => self.client.get(url),
        };
        decode(checked(
            builder
                .bearer_auth(&self.token)
                .header("Accept", "application/json"),
        )?)
    }
    pub fn category(&self, category: &str) -> Result<Value> {
        let p = match self.call(&format!("view/{category}"), None) {
            Err(e) if e.upstream == Some(404) => return Ok(serde_json::json!({"catalog":[]})),
            other => other?,
        };
        if !p["catalog"].is_array() {
            return Err(Error::new(502, "商城炫彩目录格式异常。"));
        }
        let id = &p["player"]["accountId"];
        if !id.is_null() && id.as_u64().or_else(|| text(id).parse().ok()) != Some(self.account) {
            return Err(Error::reject("商城账号已变更，请刷新后重试。"));
        }
        Ok(p)
    }
    pub fn purchase(&self, body: &Value) -> Result<Value> {
        self.call("purchase", Some(body))
    }
}
