use std::sync::Arc;
use std::time::{Duration, Instant};

use qrcode::QrCode;
use reqwest::cookie::{CookieStore, Jar};
use reqwest::Client;
use serde_json::Value;
use url::Url;

use crate::client::{
    default_headers, request_json_raw, LOGIN_POLL_TIMEOUT_SECONDS, QRCODE_GENERATE_URL,
    QRCODE_POLL_URL,
};
use crate::errors::{AppResult, BiliError};
use crate::models::QrLoginPayload;
use crate::storage::{validate_cookies, Cookies};

#[derive(Clone)]
pub struct QrSession {
    pub qrcode_key: String,
    pub login_url: String,
    pub qr_svg: String,
    pub client: Client,
    pub jar: Arc<Jar>,
    pub created_at: Instant,
}

impl QrSession {
    pub fn payload(&self) -> QrLoginPayload {
        QrLoginPayload {
            login_url: self.login_url.clone(),
            qrcode_key: self.qrcode_key.clone(),
            qr_svg: self.qr_svg.clone(),
        }
    }

    pub fn is_expired(&self) -> bool {
        self.created_at.elapsed() >= Duration::from_secs_f64(LOGIN_POLL_TIMEOUT_SECONDS)
    }
}

pub enum QrPollOutcome {
    Waiting,
    Scanned,
    Success(Cookies),
    Expired(String),
    Unknown(String),
}

fn build_login_client() -> AppResult<(Client, Arc<Jar>)> {
    let jar = Arc::new(Jar::default());
    let client = Client::builder()
        .default_headers(default_headers(None))
        .cookie_provider(jar.clone())
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|err| BiliError::reward(format!("初始化 HTTP 客户端失败: {err}")))?;
    Ok((client, jar))
}

fn compact_json(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| value.to_string())
}

pub fn make_qr_svg(text: &str) -> AppResult<String> {
    let code = QrCode::new(text.as_bytes())
        .map_err(|err| BiliError::reward(format!("生成登录二维码失败: {err}")))?;
    let svg = code
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(264, 264)
        .quiet_zone(true)
        .build();
    Ok(svg)
}

pub async fn create_qr_session() -> AppResult<QrSession> {
    let (client, jar) = build_login_client()?;
    let payload = request_json_raw(&client, QRCODE_GENERATE_URL, None).await?;
    let code = payload.get("code").and_then(Value::as_i64).unwrap_or(-1);
    if code != 0 {
        return Err(BiliError::reward(format!(
            "获取登录二维码失败: {}",
            compact_json(&payload)
        )));
    }
    let login_url = payload
        .pointer("/data/url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let qrcode_key = payload
        .pointer("/data/qrcode_key")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if login_url.is_empty() || qrcode_key.is_empty() {
        return Err(BiliError::reward("登录二维码返回内容不完整"));
    }
    let qr_svg = make_qr_svg(&login_url)?;
    Ok(QrSession {
        qrcode_key,
        login_url,
        qr_svg,
        client,
        jar,
        created_at: Instant::now(),
    })
}

fn collect_cookies(session: &QrSession, redirect_url: Option<&str>) -> AppResult<Cookies> {
    let mut cookies = Cookies::new();
    for candidate in [
        "https://www.bilibili.com/",
        "https://api.bilibili.com/",
        "https://passport.bilibili.com/",
    ] {
        if let Ok(url) = Url::parse(candidate) {
            if let Some(header) = CookieStore::cookies(session.jar.as_ref(), &url) {
                if let Ok(text) = header.to_str() {
                    for part in text.split(';') {
                        if let Some((key, value)) = part.trim().split_once('=') {
                            let key = key.trim();
                            if !key.is_empty() && !cookies.contains_key(key) {
                                cookies.insert(key.to_string(), value.to_string());
                            }
                        }
                    }
                }
            }
        }
    }
    if let Some(redirect_url) = redirect_url {
        if let Ok(url) = Url::parse(redirect_url) {
            for (key, value) in url.query_pairs() {
                let key = key.into_owned();
                if !key.is_empty() && !cookies.contains_key(&key) {
                    cookies.insert(key, value.into_owned());
                }
            }
        }
    }
    validate_cookies(&cookies)?;
    Ok(cookies)
}

pub async fn poll_qr_session(session: &QrSession) -> AppResult<QrPollOutcome> {
    let encoded: String =
        url::form_urlencoded::byte_serialize(session.qrcode_key.as_bytes()).collect();
    let url = format!("{QRCODE_POLL_URL}?qrcode_key={encoded}");
    let payload = request_json_raw(&session.client, &url, None).await?;
    let data = payload.get("data").cloned().unwrap_or(Value::Null);
    let code = data.get("code").and_then(Value::as_i64).unwrap_or(-1);
    let message = data.get("message").and_then(Value::as_str).unwrap_or("");
    match code {
        86101 => Ok(QrPollOutcome::Waiting),
        86090 => Ok(QrPollOutcome::Scanned),
        86038 => Ok(QrPollOutcome::Expired(
            "[登录] 二维码已过期，请重试".to_string(),
        )),
        0 => {
            let redirect = data.get("url").and_then(Value::as_str);
            let cookies = collect_cookies(session, redirect)?;
            Ok(QrPollOutcome::Success(cookies))
        }
        _ => Ok(QrPollOutcome::Unknown(format!(
            "[登录] 未知状态: code={code}, message={message}"
        ))),
    }
}
