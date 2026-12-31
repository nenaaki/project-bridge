//! Backlog の課題と GitHub の Issue を文章にするときの、共通の決まり。

use serde::Deserialize;

/// 課題の詳細の文字数の上限。Claude Code は 5 万文字を超える結果をファイルに逃がすので、それより小さくする
pub const DESCRIPTION_LIMIT: usize = 12_000;

/// コメント 1 件の文字数の上限
pub const COMMENT_LIMIT: usize = 1_500;

/// 取るコメントの数
pub const COMMENT_COUNT: usize = 20;

#[derive(Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StatusFilter {
    /// 完了以外
    #[default]
    Open,
    All,
}

/// `2026-01-02T03:04:05Z` の日付の部分
pub fn date(text: &str) -> &str {
    text.get(..10).unwrap_or(text)
}

/// 長い本文を切り、切ったことと、続きを見られるところ（`service`）を書き添える
pub fn shorten(text: &str, limit: usize, service: &str) -> String {
    match text.char_indices().nth(limit) {
        Some((end, _)) => format!(
            "{}\n…（長いので {limit} 文字で切りました。続きは {service} で見られます）",
            &text[..end]
        ),
        None => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortens_by_characters() {
        assert_eq!(shorten("あいう", 3, "Backlog"), "あいう");
        assert!(shorten("あいうえ", 3, "Backlog").starts_with("あいう\n…"));
    }
}
