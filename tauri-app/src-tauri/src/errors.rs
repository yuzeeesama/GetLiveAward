use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    Reward,
    CookieInvalid,
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct BiliError {
    pub kind: ErrorKind,
    pub message: String,
}

impl BiliError {
    pub fn reward(message: impl Into<String>) -> Self {
        Self {
            kind: ErrorKind::Reward,
            message: message.into(),
        }
    }

    pub fn cookie(message: impl Into<String>) -> Self {
        Self {
            kind: ErrorKind::CookieInvalid,
            message: message.into(),
        }
    }

    pub fn cancelled() -> Self {
        Self {
            kind: ErrorKind::Cancelled,
            message: "已取消".to_string(),
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.kind == ErrorKind::Cancelled
    }

    /// 与 Python 版 `is_cookie_invalid_error` 保持一致，兼容 API 在 message 中返回登录失效的情况。
    pub fn is_cookie_invalid(&self) -> bool {
        if self.kind == ErrorKind::CookieInvalid {
            return true;
        }
        const MARKERS: [&str; 6] = [
            "code=-101",
            "code=61000",
            "账号未登录",
            "请先登录",
            "登录态",
            "Cookie 中缺少 bili_jct",
        ];
        MARKERS.iter().any(|marker| self.message.contains(marker))
    }
}

impl fmt::Display for BiliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for BiliError {}

pub type AppResult<T> = Result<T, BiliError>;

pub fn format_api_failure(stage: &str, code: i64, message: &str, detail: &str) -> String {
    let mut text = format!("[{stage}] 失败: code={code}, message={message}");
    if !detail.is_empty() {
        text.push_str(", ");
        text.push_str(detail);
    }
    text
}
