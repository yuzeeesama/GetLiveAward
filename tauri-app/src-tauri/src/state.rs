use std::collections::HashMap;
use std::sync::Arc;

use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use crate::auth::{self, QrPollOutcome, QrSession};
use crate::client::BiliClient;
use crate::errors::{AppResult, BiliError};
use crate::logging::LogSink;
use crate::models::{
    AuthStatus, AuthUpdate, ClaimOptions, QrLoginPayload, QrPollResult, TaskStatus, TaskUpdate,
};
use crate::storage::{self, Paths};

#[derive(Debug, Clone)]
struct TaskRecord {
    id: u64,
    url: String,
    task_id: String,
    title: String,
    status: TaskStatus,
    cdkey: Option<String>,
    error: Option<String>,
    run_seq: u64,
}

impl TaskRecord {
    fn update(&self) -> TaskUpdate {
        TaskUpdate {
            id: self.id,
            url: self.url.clone(),
            task_id: self.task_id.clone(),
            title: self.title.clone(),
            status: self.status,
            cdkey: self.cdkey.clone(),
            error: self.error.clone(),
        }
    }
}

struct ActiveRun {
    run_seq: u64,
    token: CancellationToken,
}

struct RuntimeState {
    next_id: u64,
    tasks: HashMap<u64, TaskRecord>,
    runs: HashMap<u64, ActiveRun>,
}

struct AuthState {
    logged_in: bool,
    uname: Option<String>,
}

pub struct AppState {
    pub paths: Paths,
    runtime: Mutex<RuntimeState>,
    auth: Mutex<AuthState>,
    qr: Mutex<Option<QrSession>>,
}

pub type SharedState = Arc<AppState>;

impl AppState {
    pub fn new(paths: Paths) -> Self {
        Self {
            paths,
            runtime: Mutex::new(RuntimeState {
                next_id: 1,
                tasks: HashMap::new(),
                runs: HashMap::new(),
            }),
            auth: Mutex::new(AuthState {
                logged_in: false,
                uname: None,
            }),
            qr: Mutex::new(None),
        }
    }

    fn log_sink(&self, app: &AppHandle) -> LogSink {
        LogSink::new(app, self.paths.log_file.clone())
    }

    pub async fn get_auth_status(&self, app: &AppHandle) -> AppResult<AuthStatus> {
        let Some(cookies) = storage::load_cookie_file(&self.paths) else {
            let mut auth = self.auth.lock().await;
            auth.logged_in = false;
            auth.uname = None;
            return Ok(AuthStatus {
                logged_in: false,
                uname: None,
            });
        };
        let client = BiliClient::new(&cookies, 10.0)?;
        match client.ensure_logged_in().await {
            Ok(uname) => {
                let mut auth = self.auth.lock().await;
                auth.logged_in = true;
                auth.uname = Some(uname.clone());
                Ok(AuthStatus {
                    logged_in: true,
                    uname: Some(uname),
                })
            }
            Err(err) if err.is_cookie_invalid() => {
                self.mark_auth_invalid(app).await;
                Ok(AuthStatus {
                    logged_in: false,
                    uname: None,
                })
            }
            Err(err) => Err(err),
        }
    }

    async fn mark_auth_invalid(&self, app: &AppHandle) {
        let changed = {
            let mut auth = self.auth.lock().await;
            let changed = auth.logged_in || auth.uname.is_some();
            auth.logged_in = false;
            auth.uname = None;
            changed
        };
        if changed {
            let _ = app.emit(
                "auth-update",
                AuthUpdate {
                    logged_in: false,
                    uname: None,
                    reason: Some("expired".to_string()),
                },
            );
        }
    }

    pub async fn create_qr_login(&self) -> AppResult<QrLoginPayload> {
        let session = auth::create_qr_session().await?;
        let payload = session.payload();
        *self.qr.lock().await = Some(session);
        Ok(payload)
    }

    pub async fn poll_qr_login(
        &self,
        app: &AppHandle,
        qrcode_key: String,
    ) -> AppResult<QrPollResult> {
        let session = {
            let guard = self.qr.lock().await;
            guard
                .as_ref()
                .filter(|session| session.qrcode_key == qrcode_key)
                .cloned()
        };
        let Some(session) = session else {
            return Ok(QrPollResult {
                status: "expired".to_string(),
                message: "二维码会话已失效，请刷新".to_string(),
            });
        };
        if session.is_expired() {
            return Ok(QrPollResult {
                status: "expired".to_string(),
                message: "[登录] 扫码登录超时，请重试".to_string(),
            });
        }
        match auth::poll_qr_session(&session).await? {
            QrPollOutcome::Waiting => Ok(QrPollResult {
                status: "waiting".to_string(),
                message: "[登录] 等待扫码".to_string(),
            }),
            QrPollOutcome::Scanned => Ok(QrPollResult {
                status: "scanned".to_string(),
                message: "[登录] 已扫码，请在手机上确认".to_string(),
            }),
            QrPollOutcome::Expired(message) => Ok(QrPollResult {
                status: "expired".to_string(),
                message,
            }),
            QrPollOutcome::Unknown(message) => Ok(QrPollResult {
                status: "unknown".to_string(),
                message,
            }),
            QrPollOutcome::Success(cookies) => {
                storage::save_cookie_file(&self.paths, &cookies)?;
                let sink = self.log_sink(app);
                sink.ok("[登录] 扫码登录成功");
                sink.ok(format!(
                    "[Cookie] 已保存到本地: {}",
                    self.paths.cookie_file.display()
                ));
                let uname = match BiliClient::new(&cookies, 10.0) {
                    Ok(client) => client
                        .ensure_logged_in()
                        .await
                        .unwrap_or_else(|_| "B站用户".to_string()),
                    Err(_) => "B站用户".to_string(),
                };
                {
                    let mut auth = self.auth.lock().await;
                    auth.logged_in = true;
                    auth.uname = Some(uname.clone());
                }
                *self.qr.lock().await = None;
                let _ = app.emit(
                    "auth-update",
                    AuthUpdate {
                        logged_in: true,
                        uname: Some(uname),
                        reason: None,
                    },
                );
                Ok(QrPollResult {
                    status: "success".to_string(),
                    message: "[登录] 扫码登录成功".to_string(),
                })
            }
        }
    }

    pub async fn logout(&self, app: &AppHandle) -> AppResult<()> {
        {
            let mut auth = self.auth.lock().await;
            auth.logged_in = false;
            auth.uname = None;
        }
        *self.qr.lock().await = None;
        match std::fs::remove_file(&self.paths.cookie_file) {
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(BiliError::reward(format!("退出登录失败: {err}"))),
        }
        self.log_sink(app).info("[登录] 已退出登录");
        let _ = app.emit(
            "auth-update",
            AuthUpdate {
                logged_in: false,
                uname: None,
                reason: Some("logout".to_string()),
            },
        );
        Ok(())
    }

    pub async fn start_tasks(
        self: &Arc<Self>,
        app: &AppHandle,
        urls: Vec<String>,
    ) -> AppResult<Vec<TaskUpdate>> {
        let mut items = Vec::new();
        for (index, raw) in urls.iter().enumerate() {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            match storage::extract_task_id(trimmed) {
                Some(task_id) => items.push((trimmed.to_string(), task_id)),
                None => {
                    return Err(BiliError::reward(format!(
                        "第 {} 条领取链接无效，未解析到 task_id。",
                        index + 1
                    )));
                }
            }
        }
        if items.is_empty() {
            return Err(BiliError::reward("请至少输入一条领取链接。"));
        }

        let mut updates = Vec::new();
        let mut spawns = Vec::new();
        {
            let mut runtime = self.runtime.lock().await;
            for (url, task_id) in items {
                let id = runtime.next_id;
                runtime.next_id += 1;
                let token = CancellationToken::new();
                let record = TaskRecord {
                    id,
                    url,
                    task_id: task_id.clone(),
                    title: format!("任务 {task_id}"),
                    status: TaskStatus::Running,
                    cdkey: None,
                    error: None,
                    run_seq: 1,
                };
                updates.push(record.update());
                runtime.tasks.insert(id, record);
                runtime.runs.insert(
                    id,
                    ActiveRun {
                        run_seq: 1,
                        token: token.clone(),
                    },
                );
                spawns.push((id, 1u64, token));
            }
        }
        for update in &updates {
            let _ = app.emit("task-update", update);
        }
        for (id, run_seq, token) in spawns {
            let app = app.clone();
            let state = Arc::clone(self);
            tokio::spawn(async move {
                execute_task(app, state, id, run_seq, token).await;
            });
        }
        Ok(updates)
    }

    pub async fn retry_task(
        self: &Arc<Self>,
        app: &AppHandle,
        id: u64,
        url: String,
    ) -> AppResult<TaskUpdate> {
        let (run_seq, token, update) = {
            let mut runtime = self.runtime.lock().await;
            if runtime.runs.contains_key(&id) {
                return Err(BiliError::reward("该任务正在运行中"));
            }
            let Some(record) = runtime.tasks.get_mut(&id) else {
                return Err(BiliError::reward("任务不存在或已清空，请重新添加链接。"));
            };
            if !url.trim().is_empty() {
                let trimmed = url.trim();
                if let Some(task_id) = storage::extract_task_id(trimmed) {
                    record.url = trimmed.to_string();
                    record.task_id = task_id;
                }
            }
            record.run_seq += 1;
            record.status = TaskStatus::Running;
            record.cdkey = None;
            record.error = None;
            let run_seq = record.run_seq;
            let token = CancellationToken::new();
            let update = record.update();
            runtime.runs.insert(
                id,
                ActiveRun {
                    run_seq,
                    token: token.clone(),
                },
            );
            (run_seq, token, update)
        };
        let _ = app.emit("task-update", &update);
        let app = app.clone();
        let state = Arc::clone(self);
        tokio::spawn(async move {
            execute_task(app, state, id, run_seq, token).await;
        });
        Ok(update)
    }

    pub async fn stop_tasks(&self, app: &AppHandle) -> AppResult<()> {
        let mut updates = Vec::new();
        let had_runs;
        {
            let mut runtime = self.runtime.lock().await;
            let ids: Vec<u64> = runtime.runs.keys().copied().collect();
            had_runs = !ids.is_empty();
            for id in ids {
                if let Some(active) = runtime.runs.remove(&id) {
                    active.token.cancel();
                    if let Some(record) = runtime.tasks.get_mut(&id) {
                        if record.run_seq == active.run_seq {
                            record.run_seq += 1;
                            record.status = TaskStatus::Cancelled;
                            record.cdkey = None;
                            record.error = None;
                            updates.push(record.update());
                        }
                    }
                }
            }
        }
        for update in &updates {
            let _ = app.emit("task-update", update);
        }
        if had_runs {
            self.log_sink(app).info("[批次] 已停止全部任务");
        }
        Ok(())
    }

    pub fn set_always_on_top(&self, app: &AppHandle, on: bool) -> Result<bool, String> {
        let window = app
            .get_webview_window("main")
            .ok_or_else(|| "主窗口不存在".to_string())?;
        window
            .set_always_on_top(on)
            .map_err(|err| err.to_string())?;
        Ok(on)
    }

    pub fn open_data_dir(&self) -> Result<(), String> {
        self.paths
            .ensure()
            .map_err(|err| format!("创建数据目录失败: {err}"))?;
        #[cfg(target_os = "windows")]
        {
            std::process::Command::new("explorer")
                .arg(&self.paths.data_dir)
                .spawn()
                .map_err(|err| format!("打开数据目录失败: {err}"))?;
        }
        #[cfg(target_os = "macos")]
        {
            std::process::Command::new("open")
                .arg(&self.paths.data_dir)
                .spawn()
                .map_err(|err| format!("打开数据目录失败: {err}"))?;
        }
        #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
        {
            std::process::Command::new("xdg-open")
                .arg(&self.paths.data_dir)
                .spawn()
                .map_err(|err| format!("打开数据目录失败: {err}"))?;
        }
        Ok(())
    }
}

async fn execute_task(
    app: AppHandle,
    state: SharedState,
    id: u64,
    run_seq: u64,
    token: CancellationToken,
) {
    let task_id = {
        let runtime = state.runtime.lock().await;
        match runtime.tasks.get(&id) {
            Some(record) => record.task_id.clone(),
            None => return,
        }
    };
    let log = LogSink::new(&app, state.paths.log_file.clone());
    let prefix = format!("[链接{id}] ");
    log.info(format!("{prefix}[任务] 开始执行领取流程"));
    log.info(format!("{prefix}[任务] 当前任务 ID: {task_id}"));

    let result = execute_claim(&state, &app, id, run_seq, &task_id, &log, &token).await;
    let mut status = TaskStatus::Failed;
    let mut cdkey = None;
    let mut error_message = None;
    match &result {
        Ok(value) => {
            status = TaskStatus::Success;
            cdkey = Some(value.clone());
        }
        Err(err) => {
            if err.is_cancelled() || token.is_cancelled() {
                status = TaskStatus::Cancelled;
                log.info(format!("{prefix}[任务] 已取消"));
            } else {
                error_message = Some(err.to_string());
                log.err(format!("{prefix}[任务] 领取失败: {err}"));
            }
        }
    }

    let update = {
        let mut runtime = state.runtime.lock().await;
        let is_current = runtime
            .tasks
            .get(&id)
            .map(|record| record.run_seq == run_seq)
            .unwrap_or(false);
        if is_current {
            runtime.runs.remove(&id);
            let record = runtime.tasks.get_mut(&id).unwrap();
            record.status = status;
            record.cdkey = cdkey;
            record.error = error_message;
            Some(record.update())
        } else {
            None
        }
    };
    if let Some(update) = update {
        let _ = app.emit("task-update", update);
    }
}

async fn execute_claim(
    state: &SharedState,
    app: &AppHandle,
    id: u64,
    run_seq: u64,
    task_id: &str,
    log: &LogSink,
    token: &CancellationToken,
) -> AppResult<String> {
    let Some(cookies) = storage::load_cookie_file(&state.paths) else {
        log.info(format!(
            "[Cookie] 本地 Cookie 不存在或不可用: {}",
            state.paths.cookie_file.display()
        ));
        state.mark_auth_invalid(app).await;
        return Err(BiliError::cookie("登录已失效，请扫码登录"));
    };
    log.info("[Cookie] 已加载本地 Cookie");
    let client = BiliClient::new(&cookies, 10.0)?;
    let login_result = tokio::select! {
        _ = token.cancelled() => return Err(BiliError::cancelled()),
        result = client.ensure_logged_in() => result,
    };
    if let Err(err) = login_result {
        if err.is_cookie_invalid() {
            log.info("[Cookie] 本地 Cookie 可能已失效，请重新扫码登录");
            state.mark_auth_invalid(app).await;
        }
        return Err(err);
    }
    let info = match client.get_award_info(task_id, log, token).await {
        Ok(info) => info,
        Err(err) => {
            if err.is_cookie_invalid() {
                log.info("[Cookie] 本地 Cookie 可能已失效，请重新扫码登录");
                state.mark_auth_invalid(app).await;
            }
            return Err(err);
        }
    };
    let title = if info.task_name.trim().is_empty() {
        info.act_name.clone()
    } else {
        info.task_name.clone()
    };
    update_task_title(state, app, id, run_seq, &title).await;

    let options = ClaimOptions::default();
    match client
        .claim_award(task_id, &info, &options, log, token)
        .await
    {
        Ok(cdkey) => {
            log.info(format!(
                "[任务] 奖励信息: act_name={}, task_name={}, award_name={}",
                info.act_name, info.task_name, info.award_name
            ));
            log.ok(format!("[任务] 领取成功，cdkey={cdkey}"));
            Ok(cdkey)
        }
        Err(err) => {
            if err.is_cookie_invalid() && !err.is_cancelled() {
                log.info("[Cookie] 领取时检测到登录失效，请重新扫码登录");
                state.mark_auth_invalid(app).await;
            }
            Err(err)
        }
    }
}

async fn update_task_title(
    state: &SharedState,
    app: &AppHandle,
    id: u64,
    run_seq: u64,
    title: &str,
) {
    let update = {
        let mut runtime = state.runtime.lock().await;
        match runtime.tasks.get_mut(&id) {
            Some(record) if record.run_seq == run_seq => {
                record.title = title.to_string();
                Some(record.update())
            }
            _ => None,
        }
    };
    if let Some(update) = update {
        let _ = app.emit("task-update", update);
    }
}
