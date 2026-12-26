use serde::Serialize;

#[derive(Debug, Clone)]
pub struct AwardInfo {
    pub act_id: String,
    pub act_name: String,
    pub task_name: String,
    pub award_name: String,
}

#[derive(Debug, Clone, Copy)]
pub struct ClaimOptions {
    pub thread_count: usize,
    pub max_retry: u32,
    pub retry_interval: f64,
}

impl Default for ClaimOptions {
    fn default() -> Self {
        Self {
            thread_count: 2,
            max_retry: 120,
            retry_interval: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Running,
    Success,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskUpdate {
    pub id: u64,
    pub url: String,
    pub task_id: String,
    pub title: String,
    pub status: TaskStatus,
    pub cdkey: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthStatus {
    pub logged_in: bool,
    pub uname: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthUpdate {
    pub logged_in: bool,
    pub uname: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QrLoginPayload {
    pub login_url: String,
    pub qrcode_key: String,
    pub qr_svg: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QrPollResult {
    pub status: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct LogEvent {
    pub time: String,
    pub level: String,
    pub message: String,
}
