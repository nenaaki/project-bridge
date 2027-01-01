//! 案件ごとの、定時に実行するプロンプト。
//!
//! 予定を作り、変えるのは、利用者が画面で行ったときだけ。MCP のツールからは触らせない
//! （課題の本文などに紛れた指示で、この PC の AI が繰り返し動くことのないように）。
//!
//! 保存先は `%APPDATA%\project-bridge\schedules.json`。作業場所は PC ごとに違うので、案件（`cases.json`）とは分ける。

pub mod clock;
mod history;
mod run;

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::local::Location;
use crate::store;
use clock::{DAY, Minute, WEEKDAYS};
pub use history::{History, Outcome, Record};
pub use run::{Finished, Stopper, run};

const FILE_VERSION: u32 = 1;
const FILE_NAME: &str = "schedules.json";
/// エラー文に出す、ファイルの中身の名前
const FILE_LABEL: &str = "定時実行の予定";

/// 予定の時刻を過ぎても、これまでなら実行する（分）。
/// 大きく遅れてから始めると、利用者が思わぬときに動くため、それより後は実行しない
const GRACE: i64 = 10;

/// 定時に実行するプロンプト 1 つ
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schedule {
    pub id: u64,
    pub case_id: u64,
    #[serde(flatten)]
    pub plan: Plan,
    pub enabled: bool,
    /// ここまでの予定は、実行したか、実行しないと決めた
    checked: Minute,
}

/// 予定のうち、利用者が決めるもの
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub name: String,
    pub prompt: String,
    pub location: Location,
    /// 実行する曜日（日曜から）
    pub days: [bool; 7],
    /// その日の 0 時からの分
    pub time: i64,
    /// 止まっている WSL を、起動して実行してよいか
    pub start_wsl: bool,
}

impl Plan {
    /// 前後の空白を除き、足りないものがあれば断る
    pub fn check(mut self) -> Result<Self, String> {
        self.name = self.name.trim().into();
        self.prompt = self.prompt.trim().into();
        if self.name.is_empty() {
            return Err("名前を入れてください".into());
        }
        if self.prompt.is_empty() {
            return Err("プロンプトを入れてください".into());
        }
        if !self.days.contains(&true) {
            return Err("曜日を 1 つ以上選んでください".into());
        }
        Ok(self)
    }

    /// `平日 09:00` の形
    pub fn when(&self) -> String {
        let days = match self.days {
            [true, true, true, true, true, true, true] => "毎日".into(),
            [false, true, true, true, true, true, false] => "平日".into(),
            days => {
                let names = WEEKDAYS.iter().zip(days).filter(|(_, on)| *on);
                names.map(|(name, _)| *name).collect::<Vec<_>>().join("・")
            }
        };
        format!("{days} {}", clock::time_label(self.time))
    }

    /// `now` までで最後の予定
    fn last(&self, now: Minute) -> Option<Minute> {
        self.near(now, -1).find(|at| *at <= now)
    }

    /// `now` より後で最初の予定
    pub fn next(&self, now: Minute) -> Option<Minute> {
        self.near(now, 1).find(|at| *at > now)
    }

    /// `now` の日から 1 週間分の予定を、近い日から順に
    fn near(&self, now: Minute, step: i64) -> impl Iterator<Item = Minute> {
        (0..=7)
            .map(move |i| Minute(now.midnight().0 + i * step * DAY + self.time))
            .filter(|at| self.days[at.weekday()])
    }
}

/// 来ている予定
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    Now,
    /// 遅れすぎたので、実行しない
    Missed(Minute),
}

impl Schedule {
    /// 来ている予定を取り出す。同じ予定は 1 度しか返さない
    pub fn take_due(&mut self, now: Minute) -> Option<Due> {
        // 時計が大きく戻されたら、戻った時刻から数え直す（少しの修正では、同じ予定を繰り返さない）
        if self.checked.0 > now.0 + DAY {
            self.checked = now;
        }
        let at = self.plan.last(now).filter(|at| *at > self.checked)?;
        if !self.enabled {
            return None;
        }
        self.checked = at;
        Some(if now.0 - at.0 <= GRACE {
            Due::Now
        } else {
            Due::Missed(at)
        })
    }
}

/// 予定の全体
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Schedules {
    list: Vec<Schedule>,
    /// 最後に使った番号。消した予定の番号は使い回さない（実行中のものや履歴と取り違えないため）
    last_id: u64,
}

#[derive(Serialize, Deserialize)]
struct SchedulesFile {
    version: u32,
    last_id: u64,
    schedules: Vec<Schedule>,
}

impl Schedules {
    pub fn get(&self, id: u64) -> Option<&Schedule> {
        self.list.iter().find(|s| s.id == id)
    }

    pub fn of_case(&self, case_id: u64) -> impl Iterator<Item = &Schedule> {
        self.list.iter().filter(move |s| s.case_id == case_id)
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Schedule> {
        self.list.iter_mut()
    }

    /// 足す。今日の時刻を過ぎていれば、次の予定から実行する
    pub fn add(&mut self, case_id: u64, plan: Plan, now: Minute) {
        self.last_id += 1;
        self.list.push(Schedule {
            id: self.last_id,
            case_id,
            plan,
            enabled: true,
            checked: now,
        });
    }

    pub fn change(&mut self, id: u64, plan: Plan, now: Minute) {
        if let Some(schedule) = self.list.iter_mut().find(|s| s.id == id) {
            schedule.plan = plan;
            schedule.checked = now;
        }
    }

    pub fn enable(&mut self, id: u64, enabled: bool, now: Minute) {
        if let Some(schedule) = self.list.iter_mut().find(|s| s.id == id) {
            schedule.enabled = enabled;
            schedule.checked = now;
        }
    }

    pub fn remove(&mut self, id: u64) {
        self.list.retain(|s| s.id != id);
    }

    pub fn load() -> Result<Self, String> {
        Self::load_from(&store::path(FILE_NAME)?)
    }

    pub fn save(&self) -> Result<(), String> {
        self.save_to(&store::path(FILE_NAME)?)
    }

    fn load_from(path: &Path) -> Result<Self, String> {
        let Some(file) = store::read_json::<SchedulesFile>(path, FILE_LABEL)? else {
            return Ok(Self::default());
        };
        store::check_version(file.version, FILE_VERSION, FILE_LABEL)?;
        Ok(Self {
            list: file.schedules,
            last_id: file.last_id,
        })
    }

    fn save_to(&self, path: &Path) -> Result<(), String> {
        let file = SchedulesFile {
            version: FILE_VERSION,
            last_id: self.last_id,
            schedules: self.list.clone(),
        };
        store::write_json(path, FILE_LABEL, &file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::TempDir;

    const WEEKDAYS_ONLY: [bool; 7] = [false, true, true, true, true, true, false];

    fn plan(days: [bool; 7]) -> Plan {
        Plan {
            name: "朝のまとめ".into(),
            prompt: "課題をまとめて\n短く".into(),
            location: Location::Windows {
                path: r"C:\app".into(),
            },
            days,
            time: 9 * 60,
            start_wsl: false,
        }
    }

    /// 2027 年 1 月の時刻（1 日は金曜）
    fn at(day: i64, hour: i64, minute: i64) -> Minute {
        Minute::new((2027, 1, day), hour * 60 + minute)
    }

    fn added(days: [bool; 7], now: Minute) -> Schedule {
        let mut schedules = Schedules::default();
        schedules.add(1, plan(days), now);
        schedules.list.remove(0)
    }

    #[test]
    fn takes_each_due_once() {
        let mut s = added(WEEKDAYS_ONLY, at(1, 8, 0));
        assert_eq!(s.take_due(at(1, 8, 59)), None);
        assert_eq!(s.take_due(at(1, 9, 0)), Some(Due::Now));
        assert_eq!(s.take_due(at(1, 9, 0)), None);
        // 時計が少し戻っても、繰り返さない
        assert_eq!(s.take_due(at(1, 8, 59)), None);
        assert_eq!(s.take_due(at(1, 9, 1)), None);
        // 土日は来ない。次は月曜
        assert_eq!(s.take_due(at(3, 12, 0)), None);
        assert_eq!(s.plan.next(at(1, 9, 0)), Some(at(4, 9, 0)));
        assert_eq!(s.take_due(at(4, 9, GRACE)), Some(Due::Now));
        // 遅れすぎたら実行しない。何日分あっても、最後の 1 つだけを伝える
        assert_eq!(
            s.take_due(at(7, 9, GRACE + 1)),
            Some(Due::Missed(at(7, 9, 0)))
        );
        assert_eq!(s.take_due(at(7, 9, GRACE + 1)), None);
    }

    #[test]
    fn starts_from_the_next_after_changes() {
        // 時刻を過ぎてから足しても、その日の分は実行しない
        let mut s = added([true; 7], at(1, 9, 5));
        assert_eq!(s.take_due(at(1, 9, 6)), None);
        assert_eq!(s.take_due(at(2, 9, 0)), Some(Due::Now));

        let mut schedules = Schedules::default();
        schedules.add(1, plan([true; 7]), at(1, 8, 0));
        let id = schedules.list[0].id;
        schedules.enable(id, false, at(1, 8, 30));
        assert_eq!(schedules.list[0].take_due(at(1, 9, 0)), None);
        // 止めていた間の分は、再開しても実行しない
        schedules.enable(id, true, at(1, 9, 1));
        assert_eq!(schedules.list[0].take_due(at(1, 9, 2)), None);
        // 時計が大きく戻されたら、その時刻から数え直す
        schedules.list[0].checked = at(20, 0, 0);
        assert_eq!(schedules.list[0].take_due(at(2, 8, 0)), None);
        assert_eq!(schedules.list[0].take_due(at(2, 9, 0)), Some(Due::Now));
        // 番号は使い回さない
        schedules.remove(id);
        schedules.add(1, plan([true; 7]), at(1, 8, 0));
        assert_ne!(schedules.list[0].id, id);
    }

    #[test]
    fn checks_and_describes_plans() {
        assert_eq!(plan([true; 7]).when(), "毎日 09:00");
        assert_eq!(plan(WEEKDAYS_ONLY).when(), "平日 09:00");
        let some = [false, true, false, true, false, false, false];
        assert_eq!(plan(some).when(), "月・水 09:00");
        assert!(plan([false; 7]).check().is_err());
        let empty = Plan {
            prompt: " \n".into(),
            ..plan([true; 7])
        };
        assert!(empty.check().is_err());
    }

    #[test]
    fn saves_and_loads_file() {
        let dir = TempDir::new("schedules");
        let path = dir.0.join(FILE_NAME);
        assert_eq!(Schedules::load_from(&path), Ok(Schedules::default()));
        let mut schedules = Schedules::default();
        schedules.add(3, plan([true; 7]), at(1, 8, 0));
        schedules.save_to(&path).unwrap();
        assert_eq!(Schedules::load_from(&path), Ok(schedules));
        std::fs::write(&path, r#"{"version":99,"last_id":0,"schedules":[]}"#).unwrap();
        assert!(Schedules::load_from(&path).is_err());
    }
}
