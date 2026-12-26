# GetLiveAward

`GetLiveAward` 是一个用于抢 Bilibili 直播奖励的桌面工具，支持扫码登录、多链接并发、自动重登和日志记录。

## Rust + Tauri v2 重构版

新的轻量版本位于 [`tauri-app/`](tauri-app/README.md)，使用 Rust + Tauri v2 + 原生 HTML/CSS/JS 实现，保留原版扫码登录、并发领取、重试与日志能力。发布时只需携带约 4.4 MiB 的单文件 `getliveaward.exe`（放到任意目录即可运行）。

- 新版使用说明、业务逻辑核对与构建方式见 [`tauri-app/README.md`](tauri-app/README.md)。
- 原 Python 版本及 `core/`、`ui/` 源码保留在仓库根目录，供对照与回退。
- 新版把 Cookie 与日志保存在 exe 同目录的 `data/`；如果把 exe 放到仓库根目录，可以直接复用原版的 `data/`。


## 项目介绍

适用于b站任意游戏的直播创作激励领取，输入活动链接后即可自动执行抢奖流程。

## 使用方法

1. 在 Bilibili 复制奖励活动链接（注意是在领取界面的链接）

   <img width="240" height="250" alt="图片" src="https://github.com/user-attachments/assets/812aad20-a07f-4f70-a20f-cd4ea5128653"/>

2. 打开release下载的 `getLiveAward`

3. 粘贴一条或多条链接 

4. 点击“全部开始” 

5. 等待结果

程序会在当前目录创建 `data/` 用于保存 Cookie 和日志。

## 免责声明

本工具仅供学习交流使用。请遵守 Bilibili 用户协议，使用者自行承担一切责任。
