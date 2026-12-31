//! Backlog のプロジェクトの使い方。利用者が案件ごとに付け、Claude Code にそのまま伝える。
//!
//! 事実を添えるだけで、読める課題の範囲は変えない。

use serde::{Deserialize, Serialize};

/// 用途。1 つのプロジェクトがいくつも兼ねることがある
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    Task,
    Customer,
    Trouble,
    Partner,
    Automation,
}

impl Purpose {
    /// 画面と文章に出す順
    pub const ALL: [Self; 5] = [
        Self::Task,
        Self::Customer,
        Self::Trouble,
        Self::Partner,
        Self::Automation,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Task => "作業タスク",
            Self::Customer => "お客様連絡",
            Self::Trouble => "不具合・問い合わせ",
            Self::Partner => "協力会社との連絡",
            Self::Automation => "自動処理",
        }
    }
}

/// 閲覧範囲。プロジェクトの中身を、どこの人まで見られるか
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Audience {
    /// 自社だけ
    Own,
    /// 協力会社
    Partner,
    Customer,
}

impl Audience {
    /// 狭い順
    pub const ALL: [Self; 3] = [Self::Own, Self::Partner, Self::Customer];

    pub fn label(self) -> &'static str {
        match self {
            Self::Own => "自社",
            Self::Partner => "協力会社",
            Self::Customer => "顧客",
        }
    }
}

/// プロジェクトの使い方
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Usage {
    #[serde(default)]
    pub purposes: Vec<Purpose>,
    /// 閲覧範囲。None は未設定（「自社だけ」とは扱わない）
    #[serde(default)]
    pub audience: Option<Audience>,
    /// AI が書き込んでよいか。None は未設定（「可」とは扱わない）
    #[serde(default)]
    pub ai_write: Option<bool>,
    #[serde(default)]
    pub note: String,
}

impl Usage {
    /// 用途を付けるか外す
    pub fn toggle(&mut self, purpose: Purpose) {
        if self.purposes.contains(&purpose) {
            self.purposes.retain(|p| *p != purpose);
        } else {
            self.purposes.push(purpose);
        }
    }

    /// 付けた用途の名前（決まった順）
    pub fn purpose_labels(&self) -> Vec<&'static str> {
        Purpose::ALL
            .into_iter()
            .filter(|p| self.purposes.contains(p))
            .map(Purpose::label)
            .collect()
    }

    /// Claude Code に渡す 1 行。未設定のものは、未設定と書く
    pub fn describe(&self) -> String {
        let purposes = match self.purpose_labels() {
            labels if labels.is_empty() => "未設定".to_string(),
            labels => labels.join("、"),
        };
        let audience = self.audience.map_or("未設定", Audience::label);
        let ai_write = match self.ai_write {
            None => "未設定",
            Some(true) => "可",
            Some(false) => "不可",
        };
        let mut text =
            format!("用途: {purposes} ／ 閲覧範囲: {audience} ／ AI の書き込み: {ai_write}");
        if !self.note.is_empty() {
            text.push_str(&format!(" ／ メモ: {}", self.note));
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_what_is_set_and_what_is_not() {
        let mut usage = Usage::default();
        assert_eq!(
            usage.describe(),
            "用途: 未設定 ／ 閲覧範囲: 未設定 ／ AI の書き込み: 未設定"
        );
        // 付けた順によらず、決まった順に出す
        usage.toggle(Purpose::Customer);
        usage.toggle(Purpose::Automation);
        usage.toggle(Purpose::Task);
        usage.toggle(Purpose::Automation);
        usage.audience = Some(Audience::Customer);
        usage.ai_write = Some(false);
        usage.note = "質問はこちら".into();
        assert_eq!(usage.purpose_labels(), ["作業タスク", "お客様連絡"]);
        assert_eq!(
            usage.describe(),
            "用途: 作業タスク、お客様連絡 ／ 閲覧範囲: 顧客 ／ AI の書き込み: 不可 ／ メモ: 質問はこちら"
        );
    }
}
