use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use serde::Serialize;

use crate::errors::{AppResult, BiliError};

pub type Cookies = BTreeMap<String, String>;

#[derive(Clone, Debug)]
pub struct Paths {
    pub data_dir: PathBuf,
    pub logs_dir: PathBuf,
    pub cookie_file: PathBuf,
    pub log_file: PathBuf,
}

impl Paths {
    pub fn resolve() -> Self {
        if let Ok(dir) = std::env::var("GETLIVEAWARD_DATA_DIR") {
            return Self::from_data_dir(PathBuf::from(dir));
        }
        let base = std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("."));
        Self::from_data_dir(base.join("data"))
    }

    pub fn from_data_dir(data_dir: PathBuf) -> Self {
        let logs_dir = data_dir.join("logs");
        Self {
            cookie_file: data_dir.join("bilibili_cookie.json"),
            log_file: logs_dir.join("claim_live_reward.log"),
            data_dir,
            logs_dir,
        }
    }

    pub fn ensure(&self) -> std::io::Result<()> {
        fs::create_dir_all(&self.data_dir)?;
        fs::create_dir_all(&self.logs_dir)?;
        Ok(())
    }
}

pub fn validate_cookies(cookies: &Cookies) -> AppResult<()> {
    let mut missing = Vec::new();
    for name in ["SESSDATA", "bili_jct"] {
        if cookies
            .get(name)
            .map(|value| value.trim().is_empty())
            .unwrap_or(true)
        {
            missing.push(name);
        }
    }
    if !missing.is_empty() {
        return Err(BiliError::reward(format!(
            "[Cookie] 缺少关键字段: {}",
            missing.join(", ")
        )));
    }
    Ok(())
}

#[derive(Serialize)]
struct CookiePayload<'a> {
    saved_at: String,
    cookies: &'a Cookies,
}

pub fn save_cookie_file(paths: &Paths, cookies: &Cookies) -> AppResult<()> {
    validate_cookies(cookies)?;
    if let Some(parent) = paths.cookie_file.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| BiliError::reward(format!("保存 Cookie 失败: {err}")))?;
    }
    let payload = CookiePayload {
        saved_at: crate::logging::timestamp(),
        cookies,
    };
    let text = serde_json::to_string_pretty(&payload)
        .map_err(|err| BiliError::reward(format!("保存 Cookie 失败: {err}")))?;
    fs::write(&paths.cookie_file, text)
        .map_err(|err| BiliError::reward(format!("保存 Cookie 失败: {err}")))?;
    Ok(())
}

/// 读取并校验本地 Cookie；文件不存在、格式错误或缺少关键字段时返回 None。
pub fn load_cookie_file(paths: &Paths) -> Option<Cookies> {
    let text = fs::read_to_string(&paths.cookie_file).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let object = value.get("cookies")?.as_object()?;
    let mut cookies = Cookies::new();
    for (key, value) in object {
        if let Some(text) = value.as_str() {
            cookies.insert(key.clone(), text.to_string());
        }
    }
    if validate_cookies(&cookies).is_err() {
        return None;
    }
    Some(cookies)
}

pub fn cookie_header(cookies: &Cookies) -> String {
    cookies
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join("; ")
}

/// 对齐原版 `_parse_task_id_from_url`：读取 query 中的 task_id（兼容 taskId）。
pub fn extract_task_id(raw_url: &str) -> Option<String> {
    let parsed = url::Url::parse(raw_url.trim()).ok()?;
    let mut task_id: Option<String> = None;
    let mut task_id_camel: Option<String> = None;
    for (key, value) in parsed.query_pairs() {
        if key == "task_id" && task_id.is_none() {
            task_id = Some(value.into_owned());
        } else if key == "taskId" && task_id_camel.is_none() {
            task_id_camel = Some(value.into_owned());
        }
    }
    let value = task_id.or(task_id_camel)?.trim().to_string();
    if value.is_empty() {
        None
    } else {
        Some(value)
    }
}
