# GetLiveAward · Rust + Tauri v2

`GetLiveAward` 的轻量重构版：用 **Rust + Tauri v2 + 原生 HTML/CSS/JS** 替代原来的 Python 桌面界面。
原 Python 版本（`../core`、`../ui`、`../app.py`）保持不动，可以直接对照或回退。

- 产品：超轻量 B 站直播活动奖励领取工具
- 发布物：单个 `getliveaward.exe`（[`src-tauri/target/release/getliveaward.exe`](src-tauri/target/release/getliveaward.exe)）
- 实测体积：**4,612,608 字节（约 4.40 MiB）**，不需要 Python、Node 或安装器即可运行
- 运行环境：Windows 10/11（自带 WebView2）或已安装 WebView2 的 Windows

## 使用

1. 运行 `getliveaward.exe`。首次打开显示二维码登录页，用哔哩哔哩 App 扫码。
   登录成功后二维码页原地切换为任务页，Cookie 保存在 exe 同目录的 `data/`。
2. 把直播激励领取页链接粘贴进输入框，**回车**或点 **+** 添加；可以一次粘贴多条（空格、换行、逗号、分号分隔）。
   一条链接需要一个 `task_id`（兼容 `taskId`）查询参数。列表里只保留一份相同链接。
3. 点 **全部开始**。每条任务显示状态、成功时的 CDK 和复制按钮，失败时显示原因和行内 **重试**。
   运行中主按钮变成红色 **停止**，会取消当前所有请求。
4. 顶栏右侧：**置顶**、**清空任务列表**；标题栏可拖动，右键可最小化或退出。
5. 底部：点日志行展开运行日志（复制 / 清空）；右侧 **深色** 切换主题，**超窄** 切换到 280px 紧凑模式。
   超窄模式把列表折叠成一行摘要，点 **查看列表** 可原地展开。
6. 账号栏右侧 **数据** 直接打开 `data/` 目录，**退出** 清空本地 Cookie 并回到扫码页。

> `GETLIVEAWARD_DATA_DIR` 环境变量可以指定另一个数据目录（开发/测试用）。
> 如果把 exe 放在仓库根目录，则默认读取仓库里已有的 `data/`，能与原版复用同一份登录 Cookie。

### 本地数据

```
data/
├── bilibili_cookie.json        # { saved_at, cookies: { SESSDATA, bili_jct, ... } }
└── logs/
    └── claim_live_reward.log   # [YYYY-MM-DD HH:MM:SS] message
```

`bilibili_cookie.json` 的布局与原版兼容（Python 版可直接读取）；文件权限沿用普通用户文件权限。

## 目录结构

```
tauri-app/
├── README.md
├── web/                             # 无构建步骤的原生前端
│   ├── index.html
│   ├── styles.css                   # 明/暗主题 + 340px / 280px 两档布局
│   └── app.js                       # 调用 Tauri IPC、状态渲染、日志抽屉
└── src-tauri/
    ├── Cargo.toml / Cargo.lock
    ├── tauri.conf.json              # 无边框透明窗口、初始 340×470、不可调整大小
    ├── capabilities/default.json
    ├── icons/                       # 由 make_icons 生成的图标（32/128/ico）
    └── src/
        ├── main.rs                  # 入口
        ├── lib.rs                   # Tauri Builder、全部 command 注册、托盘/窗口辅助
        ├── state.rs                 # AppState、登录与任务编排、事件执行
        ├── client.rs                # NAV / WBI / 任务信息 / 领取请求
        ├── auth.rs                  # 二维码生成 + 轮询 + Cookie 解析
        ├── storage.rs               # 路径、Cookie 文件、task_id 解析
        ├── logging.rs               # 文件日志 + log-event
        ├── models.rs                # TaskStatus、TaskUpdate、AuthStatus 等
        └── errors.rs                # 错误分类与 Cookie 失效识别
```

## 原版业务核对（Python → Rust）

原版入口是 `app.py` + `ui/`，业务逻辑集中在 `core/`：`auth.py` 负责扫码登录，`client.py` 负责 WBI 签名和领取，`service.py` 负责「先扫码准备 → 并行抢奖」，`storage.py` / `logging_utils.py` 负责持久化。

| 原模块 | 新位置 | 对齐的行为 |
| --- | --- | --- |
| `core/auth.py` | `auth.rs`、`state.rs` | QR generate/poll，状态码与 Cookie 保存 |
| `core/client.py` | `client.rs` | NAV 检查、WBI 签名、任务信息、并发领取 |
| `core/service.py` | `state.rs` | 领取前准备、错误分类、重新登录后继续 |
| `core/storage.py` | `storage.rs` | data 路径、Cookie 文件、link → task_id |
| `core/logging_utils.py` | `logging.rs` | 文件日志格式 + 前端实时日志 |
| `core/models.py`、`core/errors.py` | `models.rs`、`errors.rs` | 状态、API 返回与错误判定 |

### 接口与签名

- 任务信息：`https://api.bilibili.com/x/activity_components/mission/info`
- 领取：`https://api.bilibili.com/x/activity_components/mission/receive`
- 登录态：`https://api.bilibili.com/x/web-interface/nav`
- 二维码：`https://passport.bilibili.com/x/passport-login/web/qrcode/generate`、`.../poll`
- 请求头沿用原版 Firefox UA；`Referer: https://www.bilibili.com/`；`web_location = "888.126558"`。
- **WBI 签名**：GET NAV 取 `wbi_img.img_url` / `sub_url` 的文件名 key → 按原版 `MIXIN_KEY_ENC_TAB` 取前 32 位生成 mixin key → 参数加 `wts`（秒）→ 过滤值里的 `!'()*` → 按 key 排序 URL encode → `md5(query + mixin_key)` 得到 `w_rid` → 尾部追加 `&w_rid=...`。
- **任务信息**：带 `task_id + web_location + wts + w_rid`；`code=-702` 时按 1s 间隔重试、30s 截止；校验 `act_id / act_name / task_name / reward_info.award_name` 齐全。
- **领取**：表单字段顺序和内容为 `task_id, activity_id, activity_name, task_name, reward_name, gaia_vtoken="", receive_from="missionPage", csrf`（csrf 来自 Cookie 的 `bili_jct`）；同样带 WBI 签名。
- **领取并发**：每条链接 2 个 worker，最多各 120 次尝试，间隔 1s；`code=0` 必须拿到 `data.extra_info.cdkey_content` 才算成功；遇到 `code=-101` 或 `账号未登录` 即判定 Cookie 失效；任一 worker 成功/取消都会通知其他 worker 停止。取消用 `tokio_util::sync::CancellationToken`，不依赖线程强杀。
- **扫码登录**：每 1.5s 轮询，180s 超时；`86101` 等待扫码、`86090` 已扫码待确认、`86038` 已过期、`0` 成功。Cookie 来自轮询会话的 `Set-Cookie`，并补上 `data.url` 查询参数里的 Cookie。落盘前要求 `SESSDATA` 与 `bili_jct` 非空。
- **失效重登**：领取阶段遇到 Cookie 失效时发出 `auth-update`（`loggedIn:false`）→ 前端停止任务并切到二维码页 → 新登录成功后发出 `auth-update`（`loggedIn:true`）→ 前端自动继续失败/取消的任务。
- **持久化 / 日志**：Cookie JSON 带 `saved_at`；日志同时写 `data/logs/claim_live_reward.log` 并推送 `log-event`；界面日志上限 200 行。

### 与原版的有意差异

- 新 UI/提示词只要求最小命令集，因此旧版 `ClaimExecutionControl` 的**暂停/恢复**和小队长的「逐条准备后并行领奖」流程没有原样搬过来；新版点击「全部开始」会同时启动每条链接各自的「登录态检查 → 任务信息 → 领取」。单条任务仍保留 2 worker × 120 次重试、CancellationToken 取消、失败重试等原有能力。
- 旧版自动重登是在 `service.run_claim` 内部循环；新版改成 `auth-update` 事件驱动（前端收到失效事件 → 重新扫码 → 恢复未完成任务）。两条路径覆盖相同场景。
- `get_auth_status` 的额外价值：进入主界面时回显 `uname` 作为账号名；其余调用与旧版对齐。

## IPC 契约

命令（`tauri::command`）：

| 命令 | 作用 |
| --- | --- |
| `get_auth_status` | 检查本地 Cookie 是否有效，返回登录态与用户名 |
| `create_qr_login` | 生成二维码（返回 SVG 字符串） |
| `poll_qr_login` | 轮询扫码状态；成功后落盘 Cookie 并发 `auth-update` |
| `logout` | 删除 Cookie、切回未登录 |
| `start_tasks(urls)` | 校验链接、建立任务并启动领取流程 |
| `stop_tasks` | 取消所有当前领取请求 |
| `retry_task(id, url)` | 重试单条失败/停止任务 |
| `set_always_on_top(enabled)` | 切换置顶 |
| `open_data_dir` | 在资源管理器打开 `data/` |
| `resize_window(height)` / `show_window` | 按内容高度自适应（280/340 宽两档） |
| `window_minimize` / `window_close` / `start_window_drag` | 无边框标题栏所需的最小窗口控制 |

事件：

- `task-update`：`{ id, title, status, cdkey?, error?, ... }`（状态：running / success / failed / cancelled）
- `log-event`：`{ time: "HH:MM:SS", level: "info" | "ok" | "err", message }`
- `auth-update`：`{ loggedIn, uname?, reason? }`

`withGlobalTauri: true`，前端直接使用 `window.__TAURI__.core.invoke` 和 `window.__TAURI__.event.listen`，**没有额外的 JS 依赖或 bundler**。复制功能优先 `navigator.clipboard.writeText`，不可用时退回 `execCommand('copy')`。

## 依赖清单（Rust）

| crate | 版本 | 用途 |
| --- | --- | --- |
| `tauri` / `tauri-build` | 2 | 桌面窗口、IPC、内嵌前端、资源 |
| `serde` / `serde_json` | 1 | IPC 结构、Cookie JSON |
| `reqwest` | 0.13（`json`,`cookies`,`rustls`） | HTTP 客户端、Cookie jar、TLS |
| `aws-lc-rs` | 1（`prebuilt-nasm`） | rustls 加密实现；Windows 上不用额外安装 NASM |
| `tokio` / `tokio-util` | 1 / 0.7 | 异步运行时、取消令牌 |
| `qrcode` | 0.15（`std`,`svg`） | 只生成 SVG 二维码，不做图片编码 |
| `md-5` | 0.11 | WBI 的 MD5 |
| `url` | 2 | 链接解析与查询参数 |
| `time` | 0.3（`local-offset`） | 本地时间戳 |

前端 0 第三方依赖（原生 HTML/CSS/JS，`node --check web/app.js` 即可检查）。

## 构建与验证

### 环境

- Rust stable（测试时 `rustc 1.97.1` / `cargo 1.97.1`，`x86_64-pc-windows-msvc`）
- Visual Studio 2022 C++ 生成工具（或 Build Tools）+ Windows SDK
- Tauri CLI 2（测试时 `@tauri-apps/cli` 2.13.1）
- WebView2 Runtime（Win10/11 通常已预装）

普通终端里如果没有 `link.exe`，先加载 VS 开发者环境再构建：

```bat
call "C:\Program Files\Microsoft Visual Studio\2022\Community\Common7\Tools\VsDevCmd.bat" -arch=x64 -host_arch=x64
cd /d D:\Code\biliscripts\tauri-app
npm exec --yes --package=@tauri-apps/cli@2 -- tauri build --no-bundle
```

`--no-bundle` 只产出 `src-tauri/target/release/getliveaward.exe`；去掉它就会走 NSIS 安装包打包（需要联网下载 NSIS）：

```bat
npm exec --yes --package=@tauri-apps/cli@2 -- tauri build
```

如果 `Downloading .../nsis-3.13/nsis-3.13.zip` 这一步超时，可以手动下载官方压缩包并预置缓存，然后重试：

- 下载 `nsis-3.13.zip`（SHA1 `DB14F8AF2EA346B786C6AE19343F61AAF5E09B8E`），解压出里面的 `nsis-3.13` 目录。
- 把它改名为 `NSIS-3.13`，放到 `%LOCALAPPDATA%\tauri\NSIS-3.13`（目录里应有 `NSIS.exe`，SHA1 `6D45D4E8CCF18FE1FDAC9164058F356102A2ECF2`）。
- 重新执行 `tauri build`。`nsis_tauri_utils` 插件会单独下载并校验。

### 本次验证记录

- ✅ `node --check tauri-app/web/app.js`
- ✅ `cargo check`（加载 VS 开发者环境后）
- ✅ `cargo clippy --all-targets -- -D warnings`（exit 0，无警告）
- ✅ `cargo build --release` / `tauri build --no-bundle`，产出 `getliveaward.exe` **4,612,608 字节**
- ✅ 完整 `tauri build`（预置 NSIS 缓存后）：生成安装包 `src-tauri/target/release/bundle/nsis/GetLiveAward_2.0.0_x64-setup.exe`，**1,746,746 字节（约 1.67 MiB）**。CLI 曾提示 `__TAURI_BUNDLE_TYPE` 变量未找到；项目未使用 updater 插件，不影响安装包生成与运行。
- ✅ 把 exe 单独拷到临时空目录运行：窗口能启动并正常显示登录页，不依赖旁边的 DLL。
- ✅ 真实接口联调：真实 B 站二维码生成 / 轮询（`[登录] 等待扫码`）；旧 Cookie 失效时进入扫码页。
- ✅ UI 状态走查（用临时注入的 Tauri mock，不影响提交的代码）：登录 ↔ 任务页、多链接、运行中、成功/CDK、失败/重试、停止、日志展开/复制、深色主题、超窄折叠/展开、失效重新登录后自动恢复。
- ℹ️ 没有使用有效账号实际领取奖励（避免触发真实操作）；成功领取分支保留了原版同款 WBI/表单/响应校验逻辑。正式使用前请用你自己的账号完整走一遍。

### 说明

- 为保持体积，没有引入 Tauri 官方 clipboard/dialog 插件，也没有引入任何前端框架。
- `tauri.conf.json` 的窗口是透明、无边框、初始 `visible:false`，前端拿到内容高度后调用 `show_window` 并调整到真实高度（`resize_window`），避免启动时闪动。
- Tauri 命令里所有错误统一转成字符串给前端；日志里不会打印 Cookie 值。
- 发布 profile：`opt-level = "z"`、`lto = true`、`codegen-units = 1`、`strip = true`、`panic = "abort"`；不使用 UPX。
