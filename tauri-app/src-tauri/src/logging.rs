use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

use tauri::{AppHandle, Emitter};
use time::OffsetDateTime;

use crate::models::LogEvent;

#[derive(Clone)]
pub struct LogSink {
    app: AppHandle,
    file: PathBuf,
}

impl LogSink {
    pub fn new(app: &AppHandle, log_file: PathBuf) -> Self {
        Self {
            app: app.clone(),
            file: log_file,
        }
    }

    fn write(&self, level: &str, message: &str) {
        let now = local_now();
        let timestamp = format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            now.year(),
            u8::from(now.month()),
            now.day(),
            now.hour(),
            now.minute(),
            now.second()
        );
        if let Some(parent) = self.file.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(mut file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.file)
        {
            let _ = file.write_all(format!("[{timestamp}] {message}\n").as_bytes());
        }
        let _ = self.app.emit(
            "log-event",
            LogEvent {
                time: format!("{:02}:{:02}:{:02}", now.hour(), now.minute(), now.second()),
                level: level.to_string(),
                message: message.to_string(),
            },
        );
    }

    pub fn info(&self, message: impl AsRef<str>) {
        self.write("info", message.as_ref());
    }

    pub fn ok(&self, message: impl AsRef<str>) {
        self.write("ok", message.as_ref());
    }

    pub fn err(&self, message: impl AsRef<str>) {
        self.write("err", message.as_ref());
    }
}

pub fn local_now() -> OffsetDateTime {
    OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc())
}

pub fn timestamp() -> String {
    let now = local_now();
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    )
}
