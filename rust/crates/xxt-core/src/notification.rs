//! Push notifications (api/notification.py): ServerChan, Qmsg, Bark, Telegram, or the host app's
//! own (本机通知: the phone's system notification). Failures are logged, never raised.

use crate::config::Ini;
use crate::http::{Client, Request};
use once_cell::sync::Lazy;
use parking_lot::RwLock;
use serde_json::json;
use std::sync::Arc;

type Handler = Arc<dyn Fn(&str) + Send + Sync>;
static LOCAL: Lazy<RwLock<Option<Handler>>> = Lazy::new(|| RwLock::new(None));

/// How the host app shows a notification itself (Android: a system notification).
pub fn set_local_handler(h: Option<Handler>) {
    *LOCAL.write() = h;
}

pub fn has_local_handler() -> bool {
    LOCAL.read().is_some()
}

#[derive(Clone, Debug, PartialEq)]
pub enum Provider {
    None,
    Local,
    ServerChan(String),
    Qmsg(String),
    Bark(String),
    Telegram(String, String),
}

#[derive(Clone)]
pub struct Notifier {
    pub provider: Provider,
}

impl Notifier {
    pub fn none() -> Self {
        Notifier { provider: Provider::None }
    }

    /// From the [notification] section (provider, url, tg_chat_id).
    pub fn from_config(ini: &Ini) -> Self {
        if !ini.has_section("notification") {
            info!("未找到notification配置，已忽略外部通知功能");
            return Self::none();
        }
        let name = ini.get_or("notification", "provider", "");
        let url = ini.get_or("notification", "url", "");
        let provider = match name.as_str() {
            "" => {
                info!("未找到外部通知配置，已忽略外部通知功能");
                Provider::None
            }
            "Local" => {
                if has_local_handler() {
                    Provider::Local
                } else {
                    info!("当前平台不支持本机通知，已忽略通知功能");
                    Provider::None
                }
            }
            "ServerChan" | "Qmsg" | "Bark" | "Telegram" if url.is_empty() => {
                info!("未找到{}的url配置，已忽略该通知服务", name);
                Provider::None
            }
            "ServerChan" => {
                info!("已初始化Server酱通知服务，URL: {}", url);
                Provider::ServerChan(url)
            }
            "Qmsg" => {
                info!("已初始化Qmsg酱通知服务，URL: {}", url);
                Provider::Qmsg(url)
            }
            "Bark" => {
                info!("已初始化Bark通知服务，URL: {}", url);
                Provider::Bark(url)
            }
            "Telegram" => {
                let chat = ini.get_or("notification", "tg_chat_id", "");
                if chat.is_empty() {
                    info!("未找到Telegram的url或tg_chat_id配置，已忽略该通知服务");
                    Provider::None
                } else {
                    info!("已初始化Telegram通知服务，Chat_id: {} URL: {}", chat, url);
                    Provider::Telegram(url, chat)
                }
            }
            "DefaultNotification" | "Notification" => Provider::None,
            other => {
                error!("未找到名为 {} 的通知服务提供商", other);
                Provider::None
            }
        };
        Notifier { provider }
    }

    pub fn enabled(&self) -> bool {
        self.provider != Provider::None
    }

    pub fn send(&self, message: &str) {
        // error reports carry details: keep account / keys out of the pushed text too
        let message = crate::log::redact(message);
        let client = || Client::plain(None, true);
        let timeout = |r: Request| r.timeout(5.0, 15.0);
        let result = match &self.provider {
            Provider::None => return,
            Provider::Local => {
                if let Some(h) = LOCAL.read().clone() {
                    h(&message);
                }
                return;
            }
            Provider::ServerChan(url) => (
                "Server酱",
                client().send(timeout(Request::post(url).json(&json!({"text": message, "desp": message})))),
            ),
            Provider::Qmsg(url) => (
                "Qmsg酱",
                client().send(timeout(
                    Request::post(url)
                        .query("msg", &message)
                        .header("Content-Type", "application/json;charset=utf-8"),
                )),
            ),
            Provider::Bark(url) => ("Bark", client().send(timeout(Request::post(url).query("body", &message)))),
            Provider::Telegram(url, chat) => {
                let text = message.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
                (
                    "Telegram",
                    client().send(timeout(Request::post(url).form([
                        ("chat_id", chat.as_str()),
                        ("text", &text),
                        ("parse_mode", "HTML"),
                    ]))),
                )
            }
        };
        match result {
            (name, Ok(r)) if (200..300).contains(&r.status) => match r.json() {
                Some(v) => {
                    if matches!(self.provider, Provider::Telegram(..)) && v.get("ok") != Some(&json!(true)) {
                        error!("{}通知发送失败: {}", name, v);
                    } else {
                        info!("{}通知发送成功: {}", name, v);
                    }
                }
                None => error!("{}返回数据解析失败", name),
            },
            (name, Ok(r)) => error!("{}通知发送失败: HTTP {}", name, r.status),
            (name, Err(e)) => error!("{}通知发送失败: {}", name, e),
        }
    }
}
