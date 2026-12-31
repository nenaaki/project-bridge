//! Backlog を呼ぶ HTTP クライアント。

use std::sync::LazyLock;
use std::time::Duration;

/// Backlog を呼ぶ HTTP クライアント。接続を使い回せるよう、アプリで 1 つだけ作る
pub static HTTP_AGENT: LazyLock<ureq::Agent> = LazyLock::new(new_http_agent);

/// 400 台・500 台もエラーにせず、応答として返すクライアントを作る
fn new_http_agent() -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

    // 社内プロキシの証明書なども通るよう、Windows の証明書ストアを使う
    ureq::Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_global(Some(Duration::from_secs(15)))
        .http_status_as_error(false)
        // 転送先のサイトに API キーやトークンを送らない
        .max_redirects(0)
        .build()
        .into()
}
