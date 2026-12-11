# 英雄联盟精粹商店 · Rust 版

登录英雄联盟并进入大厅，双击 `英雄联盟精粹商店.exe`。商店会在独立桌面窗口中打开。再次双击会唤起已有窗口；关闭窗口会停止提交后续订单，已发出的请求会等待处理完毕。

> 建议先进游戏大厅，再双击商店。能读取客户端连接信息时，商店按普通权限启动。若连接文件失效且当前 Windows 会话中的游戏进程隐藏了连接参数，双击会弹出系统管理员授权框；选 **“是”** 继续，取消则结束此次启动。若商店比游戏先启动，请先点 **“刷新商店”**；仍未连接时关闭商店后重新双击。可用 `--no-elevate` 强制普通启动，无窗口模式也不会主动申请管理员权限。

桌面版使用 Microsoft Edge WebView2 运行时。可单独复制 EXE 到其他目录；首次启动会将内置加载器写入 `%LOCALAPPDATA%\LoLEssenceShop`。如果提示缺少运行时，请安装 Microsoft Edge WebView2 Evergreen Runtime（x64）。

本地服务默认监听 `127.0.0.1:17681`。`--headless` 只启动服务，兼容旧参数 `--no-browser`。`LOL_STORE_PORT` 可以覆盖端口，`LOL_CLIENT_LOCKFILE` 可以指定客户端连接文件。国服安装的默认位置为 `D:\英雄联盟\LeagueClient\lockfile`。连接文件失效时，程序会读取运行中的游戏客户端提供的连接参数。

网页支持按英雄筛选、跨英雄勾选、批量购买及中断。确认后逐件核价并提交蓝色精粹订单，收到成功回执后等待两秒再提交下一件。中断会保留已发出订单的结果。

## 从源码构建

在 Windows x64 上安装 Rust 工具链及其对应的链接器，在本目录执行：

```powershell
cargo test --locked
cargo build --release --locked
Copy-Item target\release\lol-essence-shop.exe .\英雄联盟精粹商店.exe
```

`src` 是 Rust 后端，`web` 是编译时嵌入的网页资源。更改网页资源后需要重新构建 EXE。

## 许可证

本项目原创代码采用 GNU 通用公共许可证第 3 版（`GPL-3.0-only`）。你可以免费或收费分发原版和修改版。分发 EXE 时，须按许可证第 6 条向接收者提供该版本的完整对应源码。详见 [LICENSE](LICENSE)。

WebView2 加载器及其他第三方组件保留各自的许可证和版权声明。见 [WebView2 许可证](vendor/webview2/LICENSE.txt) 和 [第三方声明](vendor/webview2/NOTICE.txt)。
