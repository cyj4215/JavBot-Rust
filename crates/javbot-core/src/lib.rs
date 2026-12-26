#![allow(clippy::too_many_arguments, clippy::type_complexity)]

pub mod activity;
pub mod app;
pub mod cache;
pub mod callback;
pub mod config;
pub mod db;
pub mod formatters;
pub mod handlers;
pub mod health;
pub mod healthcheck;
pub mod image_cache;
pub mod migration;
pub mod models;
pub mod navigation;
pub mod rate_limiter;
pub mod services;
pub mod telegram;
pub mod util;
pub use util::av_code;
pub use util::text as text_utils;
pub use util::timefmt;

pub mod secure_callback {
    pub use crate::callback::*;
}

pub mod fav {
    pub use crate::db::favorites::*;
}
