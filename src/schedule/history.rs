//! 定時実行の履歴。課題の内容が入りうるので、この PC の中（`schedule_history.json`）にだけ置く。

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::clock::Minute;
use super::run::Finished;
use crate::store;

const FILE_VERSION: u32 = 1;
const FILE_NAME: &str = "schedule_history.json";
const FILE_LABEL: &str = "定時実行の履歴";

/// 予定ごとに残す数
const KEEP: usize = 20;
/// 残す文章の長さの上限（文字）
const TEXT_MAX: usize = 20_000;

/// どうなったか
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Running,
    Done,
    Failed,
    /// 利用者が止めたか、時間切れ
    Stopped,
    /// 実行しなかった
    Skipped,
}

/// 履歴 1 件
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// 履歴の中で見分けるための番号
    pub id: u64,
    pub schedule_id: u64,
    /// 始めた時刻（実行しなかったものは、予定の時刻）
    pub at: Minute,
    pub outcome: Outcome,
    /// Claude Code の答えか、できなかった理由
    pub text: String,
    /// Claude Code の会話の番号
    pub session: Option<String>,
}

/// 新しいものが前
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct History {
    records: Vec<Record>,
}

#[derive(Serialize, Deserialize)]
struct HistoryFile {
    version: u32,
    records: Vec<Record>,
}

impl History {
    pub fn of(&self, schedule_id: u64) -> impl Iterator<Item = &Record> {
        let records = self.records.iter();
        records.filter(move |r| r.schedule_id == schedule_id)
    }

    pub fn start(&mut self, schedule_id: u64, at: Minute) {
        self.push(schedule_id, at, Outcome::Running, String::new());
    }

    pub fn skip(&mut self, schedule_id: u64, at: Minute, reason: &str) {
        self.push(schedule_id, at, Outcome::Skipped, reason.into());
    }

    fn push(&mut self, schedule_id: u64, at: Minute, outcome: Outcome, text: String) {
        let record = Record {
            id: self.records.iter().map(|r| r.id).max().unwrap_or(0) + 1,
            schedule_id,
            at,
            outcome,
            text,
            session: None,
        };
        self.records.insert(0, record);
        let mut count = 0;
        self.records.retain(|r| {
            count += usize::from(r.schedule_id == schedule_id);
            r.schedule_id != schedule_id || count <= KEEP
        });
    }

    /// 実行中のものに、結果を書く（予定ごと消されていれば、何もしない）
    pub fn finish(&mut self, schedule_id: u64, finished: Finished) {
        let mut records = self.records.iter_mut();
        let running =
            records.find(|r| r.schedule_id == schedule_id && r.outcome == Outcome::Running);
        if let Some(record) = running {
            record.outcome = finished.outcome;
            record.session = finished.session;
            record.text = match finished.text.char_indices().nth(TEXT_MAX) {
                Some((end, _)) => format!("{}\n…（長いので、ここまで）", &finished.text[..end]),
                None => finished.text,
            };
        }
    }

    pub fn remove(&mut self, schedule_id: u64) {
        self.records.retain(|r| r.schedule_id != schedule_id);
    }

    pub fn load() -> Result<Self, String> {
        Self::load_from(&store::path(FILE_NAME)?)
    }

    pub fn save(&self) -> Result<(), String> {
        self.save_to(&store::path(FILE_NAME)?)
    }

    fn load_from(path: &Path) -> Result<Self, String> {
        let Some(file) = store::read_json::<HistoryFile>(path, FILE_LABEL)? else {
            return Ok(Self::default());
        };
        store::check_version(file.version, FILE_VERSION, FILE_LABEL)?;
        let mut records = file.records;
        // 実行中のままのものは、途中でアプリが終わっている（実行していたものも一緒に終わる）
        for record in &mut records {
            if record.outcome == Outcome::Running {
                record.outcome = Outcome::Failed;
                record.text = "実行の途中で project-bridge が終わったので、止まりました".into();
            }
        }
        Ok(Self { records })
    }

    fn save_to(&self, path: &Path) -> Result<(), String> {
        let file = HistoryFile {
            version: FILE_VERSION,
            records: self.records.clone(),
        };
        store::write_json(path, FILE_LABEL, &file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::TempDir;

    fn done(text: String) -> Finished {
        Finished {
            outcome: Outcome::Done,
            text,
            session: Some("s".into()),
        }
    }

    #[test]
    fn keeps_recent_records_per_schedule() {
        let mut history = History::default();
        history.skip(2, Minute(0), "理由");
        for i in 0..30 {
            history.start(1, Minute(i));
            history.finish(1, done(format!("{i}")));
        }
        assert_eq!(history.of(1).count(), KEEP);
        assert_eq!(history.of(1).next().unwrap().text, "29");
        // ほかの予定のものは消さない
        assert_eq!(history.of(2).count(), 1);
        history.start(1, Minute(99));
        history.finish(1, done("あ".repeat(TEXT_MAX + 1)));
        assert!(history.of(1).next().unwrap().text.ends_with("ここまで）"));
        history.remove(1);
        // 消した予定の結果が、あとから届いても困らない
        history.finish(1, done(String::new()));
        assert_eq!(history.of(1).count(), 0);
    }

    #[test]
    fn tells_what_was_cut_short() {
        let dir = TempDir::new("schedule-history");
        let path = dir.0.join(FILE_NAME);
        let mut history = History::default();
        history.start(1, Minute(5));
        history.save_to(&path).unwrap();
        let loaded = History::load_from(&path).unwrap();
        let record = loaded.of(1).next().unwrap();
        assert_eq!(record.outcome, Outcome::Failed);
        assert!(record.text.contains("途中で"));
    }
}
