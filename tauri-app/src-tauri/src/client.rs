use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use md5::{Digest, Md5};
use reqwest::header::{HeaderMap, HeaderValue, CONTENT_TYPE, COOKIE, REFERER, USER_AGENT};
use reqwest::Client;
use serde_json::Value;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::errors::{format_api_failure, AppResult, BiliError, ErrorKind};
use crate::logging::LogSink;
use crate::models::{AwardInfo, ClaimOptions};
use crate::storage::{cookie_header, Cookies};

pub const MISSION_INFO_URL: &str = "https://api.bilibili.com/x/activity_components/mission/info";
pub const MISSION_RECEIVE_URL: &str =
    "https://api.bilibili.com/x/activity_components/mission/receive";
pub const NAV_URL: &str = "https://api.bilibili.com/x/web-interface/nav";
pub const QRCODE_GENERATE_URL: &str =
    "https://passport.bilibili.com/x/passport-login/web/qrcode/generate";
pub const QRCODE_POLL_URL: &str = "https://passport.bilibili.com/x/passport-login/web/qrcode/poll";

pub const DEFAULT_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:150.0) Gecko/20100101 Firefox/150.0";
pub const WEB_LOCATION: &str = "888.126558";

const MISSION_INFO_RETRY_SECONDS: f64 = 30.0;
const MISSION_INFO_RETRY_INTERVAL: f64 = 1.0;
pub const LOGIN_POLL_TIMEOUT_SECONDS: f64 = 180.0;

const MIXIN_KEY_ENC_TAB: [usize; 64] = [
    46, 47, 18, 2, 53, 8, 23, 32, 15, 50, 10, 31, 58, 3, 45, 35, 27, 43, 5, 49, 33, 9, 42, 19, 29,
    28, 14, 39, 12, 38, 41, 13, 37, 48, 7, 16, 24, 55, 40, 61, 26, 17, 0, 1, 60, 51, 30, 4, 22, 25,
    54, 21, 56, 59, 6, 63, 57, 62, 11, 36, 20, 34, 44, 52,
];

pub fn default_headers(extra_cookie: Option<&str>) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(USER_AGENT, HeaderValue::from_static(DEFAULT_USER_AGENT));
    headers.insert(
        REFERER,
        HeaderValue::from_static("https://www.bilibili.com/"),
    );
    if let Some(cookie) = extra_cookie {
        if let Ok(value) = HeaderValue::from_str(cookie) {
            headers.insert(COOKIE, value);
        }
    }
    headers
}

/// 与原版一致：非 2xx 返回 `HTTP <code> 请求失败: <body>`，网络错误和 JSON 错误保留中文提示。
pub async fn request_json_raw(client: &Client, url: &str, form: Option<&str>) -> AppResult<Value> {
    let mut request = if form.is_some() {
        client.post(url)
    } else {
        client.get(url)
    };
    if let Some(body) = form {
        request = request
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(body.to_string());
    }
    let response = request
        .send()
        .await
        .map_err(|err| BiliError::reward(format!("网络请求失败: {err}")))?;
    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|err| BiliError::reward(format!("网络请求失败: {err}")))?;
    if !status.is_success() {
        return Err(BiliError::reward(format!(
            "HTTP {} 请求失败: {text}",
            status.as_u16()
        )));
    }
    serde_json::from_str::<Value>(&text).map_err(|_| BiliError::reward("接口返回了无法解析的 JSON"))
}

#[derive(Clone)]
pub struct BiliClient {
    http: Client,
    cookies: Cookies,
}

impl BiliClient {
    pub fn new(cookies: &Cookies, timeout_secs: f64) -> AppResult<Self> {
        let cookie = cookie_header(cookies);
        let headers = default_headers(if cookie.is_empty() {
            None
        } else {
            Some(&cookie)
        });
        let http = Client::builder()
            .default_headers(headers)
            .timeout(Duration::from_secs_f64(timeout_secs.max(1.0)))
            .build()
            .map_err(|err| BiliError::reward(format!("初始化 HTTP 客户端失败: {err}")))?;
        Ok(Self {
            http,
            cookies: cookies.clone(),
        })
    }

    async fn request_json(&self, url: &str, form: Option<&str>) -> AppResult<Value> {
        request_json_raw(&self.http, url, form).await
    }

    fn get_csrf(&self) -> AppResult<String> {
        self.cookies
            .get("bili_jct")
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .ok_or_else(|| BiliError::reward("Cookie 中缺少 bili_jct，无法提交领取请求"))
    }

    async fn get_wbi_keys(&self) -> AppResult<(String, String)> {
        let payload = self.request_json(NAV_URL, None).await?;
        let img_url = payload
            .pointer("/data/wbi_img/img_url")
            .and_then(Value::as_str)
            .unwrap_or("");
        let sub_url = payload
            .pointer("/data/wbi_img/sub_url")
            .and_then(Value::as_str)
            .unwrap_or("");
        let file_stem = |url: &str| {
            url.rsplit('/')
                .next()
                .unwrap_or(url)
                .split('.')
                .next()
                .unwrap_or("")
                .to_string()
        };
        let img_key = file_stem(img_url);
        let sub_key = file_stem(sub_url);
        if img_key.is_empty() || sub_key.is_empty() {
            return Err(BiliError::reward("获取 WBI 密钥失败"));
        }
        Ok((img_key, sub_key))
    }

    /// 复刻原版 WBI 签名：每次签名都重新从 NAV 取 key，参数按 key 排序并过滤 `!'()*`。
    pub async fn get_web_sign(&self, params: &[(&str, &str)]) -> AppResult<String> {
        let (img_key, sub_key) = self.get_wbi_keys().await?;
        let mut mixin_source = String::with_capacity(img_key.len() + sub_key.len());
        mixin_source.push_str(&img_key);
        mixin_source.push_str(&sub_key);
        let mixin_key: String = MIXIN_KEY_ENC_TAB
            .iter()
            .take(32)
            .map(|&index| mixin_source.as_bytes().get(index).copied().unwrap_or(b' ') as char)
            .collect();

        let mut map: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
        for (key, value) in params {
            let cleaned: String = value
                .chars()
                .filter(|ch| !matches!(ch, '!' | '\'' | '(' | ')' | '*'))
                .collect();
            map.insert((*key).to_string(), cleaned);
        }
        let wts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        map.insert("wts".to_string(), wts.to_string());

        let query = encode_pairs(map.iter());
        let digest = Md5::digest(format!("{query}{mixin_key}").as_bytes());
        let w_rid: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        // Same order as the Python implementation: `urlencode(sanitized)` and
        // then append `w_rid` at the end of the query string.
        Ok(format!("{query}&w_rid={w_rid}"))
    }

    /// 校验登录态并在 Cookie 合法时返回昵称（与 ensure_logged_in 的校验顺序一致）。
    pub async fn ensure_logged_in(&self) -> AppResult<String> {
        let payload = self.request_json(NAV_URL, None).await?;
        let is_login = payload
            .pointer("/data/isLogin")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !is_login {
            return Err(BiliError::cookie(
                "[Cookie] 当前登录态无效: NAV isLogin=false",
            ));
        }
        let _ = self.get_csrf()?;
        let uname = payload
            .pointer("/data/uname")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        Ok(if uname.is_empty() {
            "B站用户".to_string()
        } else {
            uname.to_string()
        })
    }

    pub async fn get_award_info(
        &self,
        task_id: &str,
        log: &LogSink,
        token: &CancellationToken,
    ) -> AppResult<AwardInfo> {
        if token.is_cancelled() {
            return Err(BiliError::cancelled());
        }
        let deadline = Instant::now() + Duration::from_secs_f64(MISSION_INFO_RETRY_SECONDS);
        let mut attempt = 0u32;
        loop {
            attempt += 1;
            let params = [("task_id", task_id), ("web_location", WEB_LOCATION)];
            let query = tokio::select! {
                _ = token.cancelled() => return Err(BiliError::cancelled()),
                result = self.get_web_sign(&params) => result?,
            };
            let url = format!("{MISSION_INFO_URL}?{query}");
            let payload = tokio::select! {
                _ = token.cancelled() => return Err(BiliError::cancelled()),
                result = self.request_json(&url, None) => result?,
            };
            let code = payload.get("code").and_then(Value::as_i64).unwrap_or(-1);
            let message = payload.get("message").and_then(Value::as_str).unwrap_or("");
            if code == 0 {
                let data = payload.get("data").unwrap_or(&Value::Null);
                let reward_info = data.get("reward_info").unwrap_or(&Value::Null);
                let info = AwardInfo {
                    act_id: value_to_string(data.get("act_id")),
                    act_name: value_to_string(data.get("act_name")),
                    task_name: value_to_string(data.get("task_name")),
                    award_name: value_to_string(reward_info.get("award_name")),
                };
                if info.act_id.is_empty()
                    || info.act_name.is_empty()
                    || info.task_name.is_empty()
                    || info.award_name.is_empty()
                {
                    return Err(BiliError::reward("奖励信息字段不完整，无法继续领取"));
                }
                return Ok(info);
            }
            let error = format_api_failure("领取-任务信息", code, message, "");
            log.err(error.clone());
            if code != -702 || Instant::now() >= deadline {
                return Err(BiliError::reward(error));
            }
            let remaining = deadline
                .saturating_duration_since(Instant::now())
                .as_secs_f64();
            log.info(format!(
                "[领取-任务信息] 重试: attempt={attempt}, wait=1.0s, remaining~={remaining:.0}s"
            ));
            tokio::select! {
                _ = token.cancelled() => return Err(BiliError::cancelled()),
                _ = tokio::time::sleep(Duration::from_secs_f64(MISSION_INFO_RETRY_INTERVAL)) => {}
            }
        }
    }

    pub async fn claim_award(
        &self,
        task_id: &str,
        award_info: &AwardInfo,
        options: &ClaimOptions,
        log: &LogSink,
        token: &CancellationToken,
    ) -> AppResult<String> {
        let csrf = self.get_csrf()?;
        let fields: Vec<(String, String)> = vec![
            ("task_id".to_string(), task_id.to_string()),
            ("activity_id".to_string(), award_info.act_id.clone()),
            ("activity_name".to_string(), award_info.act_name.clone()),
            ("task_name".to_string(), award_info.task_name.clone()),
            ("reward_name".to_string(), award_info.award_name.clone()),
            ("gaia_vtoken".to_string(), String::new()),
            ("receive_from".to_string(), "missionPage".to_string()),
            ("csrf".to_string(), csrf),
        ];
        let form_body = encode_pairs(fields.iter().map(|(key, value)| (key, value)));
        let stop = Arc::new(AtomicBool::new(false));
        let errors: Arc<StdMutex<Vec<String>>> = Arc::new(StdMutex::new(Vec::new()));
        let mut workers = JoinSet::new();
        for worker_id in 1..=options.thread_count.max(1) {
            let client = self.clone();
            let log = log.clone();
            let token = token.clone();
            let stop = stop.clone();
            let errors = errors.clone();
            let form_body = form_body.clone();
            let options = *options;
            workers.spawn(async move {
                claim_worker(
                    worker_id, client, form_body, options, log, token, stop, errors,
                )
                .await
            });
        }

        while let Some(joined) = workers.join_next().await {
            match joined {
                Ok(Ok(cdkey)) => {
                    workers.abort_all();
                    return Ok(cdkey);
                }
                Ok(Err(err)) => {
                    if err.is_cancelled() {
                        workers.abort_all();
                        return Err(err);
                    }
                    if err.kind == ErrorKind::CookieInvalid {
                        workers.abort_all();
                        return Err(err);
                    }
                    // 其余错误由 worker 内部记录并继续重试，这里只等待其他并发 worker 的结果。
                }
                Err(join_error) => {
                    if !join_error.is_cancelled() {
                        log.err(format!("[领取-提交] 并发任务异常: {join_error}"));
                    }
                }
            }
        }
        let _ = errors;
        Err(BiliError::reward("领取失败，所有线程都未成功"))
    }
}

#[allow(clippy::too_many_arguments)]
async fn claim_worker(
    worker_id: usize,
    client: BiliClient,
    form_body: String,
    options: ClaimOptions,
    log: LogSink,
    token: CancellationToken,
    stop: Arc<AtomicBool>,
    errors: Arc<StdMutex<Vec<String>>>,
) -> AppResult<String> {
    for attempt in 1..=options.max_retry {
        if token.is_cancelled() {
            return Err(BiliError::cancelled());
        }
        if stop.load(Ordering::SeqCst) {
            return Err(BiliError::reward(format!("worker-{worker_id} cancelled")));
        }
        let request = async {
            let query = client.get_web_sign(&[]).await?;
            let url = format!("{MISSION_RECEIVE_URL}?{query}");
            client.request_json(&url, Some(form_body.as_str())).await
        };
        let response = tokio::select! {
            _ = token.cancelled() => return Err(BiliError::cancelled()),
            result = request => result,
        };
        match response {
            Ok(payload) => {
                let code = payload.get("code").and_then(Value::as_i64).unwrap_or(-1);
                let message = payload.get("message").and_then(Value::as_str).unwrap_or("");
                if code == 0 {
                    let cdkey = payload
                        .pointer("/data/extra_info/cdkey_content")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    if !cdkey.is_empty() {
                        stop.store(true, Ordering::SeqCst);
                        return Ok(cdkey);
                    }
                    let error_text = "领取成功，但返回中缺少 cdkey_content".to_string();
                    log.err(format!(
                        "[领取-提交] 异常: worker={worker_id}, attempt={attempt}, error={error_text}"
                    ));
                    push_error(
                        &errors,
                        format!("worker-{worker_id} attempt-{attempt}: {error_text}"),
                    );
                } else if code == -101 || message.contains("账号未登录") {
                    stop.store(true, Ordering::SeqCst);
                    let detail = format!("worker={worker_id}, attempt={attempt}");
                    return Err(BiliError::cookie(format_api_failure(
                        "领取-提交",
                        code,
                        message,
                        &detail,
                    )));
                } else {
                    let detail = format!("worker={worker_id}, attempt={attempt}");
                    let error_text = format_api_failure("领取-提交", code, message, &detail);
                    log.err(error_text);
                    push_error(
                        &errors,
                        format!(
                            "worker-{worker_id} attempt-{attempt}: code={code}, message={message}"
                        ),
                    );
                }
            }
            Err(err) => {
                if err.is_cancelled() {
                    return Err(err);
                }
                if err.kind == ErrorKind::CookieInvalid {
                    stop.store(true, Ordering::SeqCst);
                    return Err(err);
                }
                log.err(format!(
                    "[领取-提交] 异常: worker={worker_id}, attempt={attempt}, error={err}"
                ));
                push_error(
                    &errors,
                    format!("worker-{worker_id} attempt-{attempt}: {err}"),
                );
            }
        }
        if attempt < options.max_retry && !stop.load(Ordering::SeqCst) {
            if token.is_cancelled() {
                return Err(BiliError::cancelled());
            }
            tokio::select! {
                _ = token.cancelled() => return Err(BiliError::cancelled()),
                _ = tokio::time::sleep(Duration::from_secs_f64(options.retry_interval)) => {}
            }
        }
    }
    Err(BiliError::reward(format!(
        "worker-{worker_id} 超过最大重试次数"
    )))
}

fn push_error(errors: &Arc<StdMutex<Vec<String>>>, message: String) {
    if let Ok(mut list) = errors.lock() {
        list.push(message);
    }
}

fn encode_pairs<'a, I>(pairs: I) -> String
where
    I: IntoIterator<Item = (&'a String, &'a String)>,
{
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    for (key, value) in pairs {
        serializer.append_pair(key, value);
    }
    serializer.finish()
}

fn value_to_string(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
}
