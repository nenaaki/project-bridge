//! GitHub。問い合わせは読み取りだけで、`api.rs` に集める（ログインと一覧は `auth.rs`）。

pub mod api;
pub mod auth;
pub mod issues;
pub mod rules;
