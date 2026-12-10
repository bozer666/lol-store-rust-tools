# 英雄联盟精粹商店 · Rust 版

登录英雄联盟并进入大厅，然后双击本目录下的 `英雄联盟精粹商店.exe`。保持服务窗口打开，浏览器会显示商店。关闭窗口即可退出。单独复制 EXE 到其他目录也可以运行。

Rust 版默认监听 `127.0.0.1:17681`，原版使用 `17680`。重复启动同一端口的 Rust 版会打开已有服务。`--no-browser` 只启动服务。`LOL_STORE_PORT` 可以覆盖端口，`LOL_CLIENT_LOCKFILE` 可以指定客户端连接文件。国服安装的默认位置为 `D:\英雄联盟\LeagueClient\lockfile`。连接文件失效时，程序会读取运行中的游戏客户端提供的连接参数。

网页支持按英雄筛选、跨英雄勾选、批量购买及中断。确认后逐件核价并提交蓝色精粹订单，收到成功回执后等待两秒再提交下一件。中断会保留已发出订单的结果。

## 从源码构建

在 Windows x64 上安装 Rust 工具链及其对应的链接器，在本目录执行：

```powershell
cargo test --locked
cargo build --release --locked
Copy-Item target\release\lol-essence-shop.exe .\英雄联盟精粹商店.exe
```

`src` 是 Rust 后端，`web` 是编译时嵌入的网页资源。更改网页资源后需要重新构建 EXE。
