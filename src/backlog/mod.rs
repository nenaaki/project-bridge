//! Backlog に OAuth 2.0 か API キーでアクセスできるかを確かめる。スペースはいくつでも登録できる。
//!
//! スペース（xxx.backlog.jp など）と認証情報は Windows の資格情報マネージャーに保存する。
//! OAuth のログインの流れは `oauth.rs` にある。
//! API キーは利用者が標準ブラウザで Backlog の「個人設定 > API」を開いて発行し、アプリに貼る。
//!
//! 保存の形（サービス名はどれも `project-bridge`）:
//! - `backlog:<スペース>` … そのスペースの API キー
//! - `backlog-oauth:<スペース>` … そのスペースの OAuth のリフレッシュトークン（あれば API キーより優先する）
//! - `backlog-oauth-app` … OAuth の client_id と client_secret（JSON。全スペースで共通）
//! - `backlog-spaces` … 登録したスペースの一覧（JSON の配列。登録した順）
//!
//! 資格情報 1 件に入る大きさには上限（約 2.5 KB）があるので、キーは 1 件にまとめずスペースごとに分ける。
//! アクセストークンは 1 時間で切れるので保存せず、メモリーにだけ持つ。

mod client;
mod http;
pub mod issues;
pub mod oauth;
mod secrets;
pub mod spaces;
mod tokens;

pub use client::{
    BacklogStatus, MYSELF, Project, check, finish_oauth, get_json, list_projects, verify,
};
pub use tokens::load_app as load_oauth_app;
