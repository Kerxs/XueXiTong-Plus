//! 学习通 PLUS task engine (Rust port of main.py + api/ + core/).

#[macro_use]
pub mod log;
pub mod account;
pub mod aichat;
pub mod aiproviders;
pub mod answer;
pub mod captcha;
pub mod chaoxing;
pub mod cipher;
pub mod cloudmodels;
pub mod config;
pub mod cookies;
pub mod courses;
pub mod decode;
pub mod error;
pub mod event;
pub mod font;
pub mod homework;
pub mod http;
pub mod images;
pub mod live;
pub mod manual;
pub mod matching;
pub mod net;
pub mod notification;
pub mod ocr;
pub mod paths;
pub mod pause;
#[cfg(feature = "promo")]
pub mod promo;
pub mod protocol;
pub mod rules;
pub mod run;
pub mod scheduler;
pub mod schema;
pub mod secret;
pub mod settings;
pub mod stop;
pub mod telemetry;
#[cfg(test)]
pub(crate) mod testsrv;
pub mod util;

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
