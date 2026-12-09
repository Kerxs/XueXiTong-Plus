//! Task errors (api/exceptions.py + the control-flow exceptions of main.py).

#[derive(Debug, thiserror::Error)]
pub enum TaskError {
    #[error("{0}")]
    Login(String),
    #[error("{0}")]
    InputFormat(String),
    #[error("{0}")]
    MaxRetry(String),
    /// A video report hit a captcha that could not be passed 3 times.
    #[error("验证码无法通过: {0}")]
    CaptchaBlocked(String),
    #[error("{0}")]
    FontDecode(String),
    /// The chapter test was already graded: success, nothing to submit.
    #[error("已批阅")]
    AlreadyGraded,
    /// The whole run must stop (chapter given up after relogin, user stop).
    #[error("{0}")]
    RunStopped(String),
    #[error(transparent)]
    Http(#[from] crate::http::HttpError),
    #[error("{0}")]
    Other(String),
}

impl TaskError {
    pub fn other(msg: impl Into<String>) -> Self {
        TaskError::Other(msg.into())
    }
    /// Connection-level failure: wait for the network instead of counting a retry.
    pub fn is_tls(&self) -> bool {
        matches!(self, TaskError::Http(e) if e.is_tls())
    }
    pub fn is_network(&self) -> bool {
        matches!(self, TaskError::Http(e) if e.is_network())
    }
    pub fn kind(&self) -> &'static str {
        match self {
            TaskError::Login(_) => "LoginError",
            TaskError::InputFormat(_) => "InputFormatError",
            TaskError::MaxRetry(_) => "MaxRetryExceeded",
            TaskError::CaptchaBlocked(_) => "CaptchaBlocked",
            TaskError::FontDecode(_) => "FontDecodeError",
            TaskError::AlreadyGraded => "AlreadyGraded",
            TaskError::RunStopped(_) => "RunStopped",
            TaskError::Http(e) if e.is_timeout() => "Timeout",
            TaskError::Http(e) if e.is_network() => "ConnectionError",
            TaskError::Http(_) => "RequestException",
            TaskError::Other(_) => "Exception",
        }
    }
}

impl From<serde_json::Error> for TaskError {
    fn from(e: serde_json::Error) -> Self {
        TaskError::Other(format!("JSON 解析失败: {e}"))
    }
}

impl From<std::io::Error> for TaskError {
    fn from(e: std::io::Error) -> Self {
        TaskError::Other(format!("文件读写失败: {e}"))
    }
}

pub type Result<T> = std::result::Result<T, TaskError>;
