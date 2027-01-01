//! 定時に実行するプロンプトの予定と、その実行・履歴。1 つずつ順に実行する。

use std::collections::VecDeque;
use std::time::Duration;

use gpui::{Context, Entity};

use super::Workspace;
use crate::log;
use crate::schedule::clock::Minute;
use crate::schedule::{self, Due, Finished, History, Plan, Schedule, Schedules, Stopper};

/// 予定が来ているかを見る間隔
const TICK: Duration = Duration::from_secs(15);

pub struct ScheduleState {
    workspace: Entity<Workspace>,
    schedules: Schedules,
    history: History,
    /// 順番を待っている予定
    queue: VecDeque<u64>,
    running: Option<(u64, Stopper)>,
    /// 読めなかったか、保存できなかった理由
    error: Option<String>,
    /// ファイルを読めなかった（上書きしないよう、変更も実行も止める）
    broken: bool,
}

impl ScheduleState {
    pub fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
        let loaded = Schedules::load().and_then(|s| Ok((s, History::load()?)));
        cx.spawn(async move |this, cx| {
            // 起動したときに過ぎていた予定も、ここで見る
            while this.update(cx, |state, cx| state.tick(cx)).is_ok() {
                cx.background_executor().timer(TICK).await;
            }
        })
        .detach();
        let error = loaded.as_ref().err().cloned();
        let (schedules, history) = loaded.unwrap_or_default();
        Self {
            workspace,
            schedules,
            history,
            queue: VecDeque::new(),
            running: None,
            broken: error.is_some(),
            error,
        }
    }

    pub fn of_case(&self, case_id: u64) -> impl Iterator<Item = &Schedule> {
        self.schedules.of_case(case_id)
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    pub fn error(&self) -> Option<&String> {
        self.error.as_ref()
    }

    pub fn is_broken(&self) -> bool {
        self.broken
    }

    pub fn is_running(&self, id: u64) -> bool {
        self.running
            .as_ref()
            .is_some_and(|(running, _)| *running == id)
    }

    pub fn is_waiting(&self, id: u64) -> bool {
        self.queue.contains(&id)
    }

    /// 足すか、`id` のものを変える
    pub fn put(&mut self, id: Option<u64>, case_id: u64, plan: Plan, cx: &mut Context<Self>) {
        let now = Minute::now();
        self.edit(
            |schedules| match id {
                Some(id) => schedules.change(id, plan, now),
                None => schedules.add(case_id, plan, now),
            },
            cx,
        );
    }

    pub fn enable(&mut self, id: u64, enabled: bool, cx: &mut Context<Self>) {
        self.edit(|schedules| schedules.enable(id, enabled, Minute::now()), cx);
    }

    /// 予定を履歴ごと消す。実行中なら止める
    pub fn remove(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.broken {
            return;
        }
        self.stop(id, cx);
        self.history.remove(id);
        self.edit(|schedules| schedules.remove(id), cx);
        self.save_history();
    }

    /// 消した案件の予定を消す（番号が使い回されると、ほかの案件の予定になってしまう）
    pub fn remove_case(&mut self, case_id: u64, cx: &mut Context<Self>) {
        let ids: Vec<u64> = self.of_case(case_id).map(|s| s.id).collect();
        for id in ids {
            self.remove(id, cx);
        }
    }

    /// 予定の時刻を待たずに実行する
    pub fn run_now(&mut self, id: u64, cx: &mut Context<Self>) {
        if !self.broken && !self.is_running(id) && !self.is_waiting(id) {
            self.queue.push_back(id);
            self.start_next(cx);
            cx.notify();
        }
    }

    /// 実行を止めるか、順番を待つのをやめる
    pub fn stop(&mut self, id: u64, cx: &mut Context<Self>) {
        self.queue.retain(|waiting| *waiting != id);
        if let Some((_, stopper)) = self.running.as_ref().filter(|(running, _)| *running == id) {
            stopper.stop("利用者が止めました");
        }
        cx.notify();
    }

    fn edit(&mut self, edit: impl FnOnce(&mut Schedules), cx: &mut Context<Self>) {
        if !self.broken {
            edit(&mut self.schedules);
            self.error = self.schedules.save().err();
            cx.notify();
        }
    }

    fn save_history(&mut self) {
        if let Err(e) = self.history.save() {
            self.error = Some(e);
        }
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        if self.broken {
            return;
        }
        let now = Minute::now();
        let due: Vec<(u64, Due)> = self
            .schedules
            .iter_mut()
            .filter_map(|s| Some((s.id, s.take_due(now)?)))
            .collect();
        if due.is_empty() {
            return;
        }
        // 途中で止まっても同じ予定を繰り返さないよう、始める前に保存する
        self.error = self.schedules.save().err();
        for (id, due) in due {
            match due {
                Due::Missed(at) => self.history.skip(
                    id,
                    at,
                    "この時刻に project-bridge が動いていなかったか、PC がスリープしていたので、実行しませんでした",
                ),
                Due::Now if self.is_running(id) || self.is_waiting(id) => self.history.skip(
                    id,
                    now,
                    "前の実行が終わっていなかったので、実行しませんでした",
                ),
                Due::Now => self.queue.push_back(id),
            }
        }
        self.save_history();
        self.start_next(cx);
        cx.notify();
    }

    fn start_next(&mut self, cx: &mut Context<Self>) {
        while self.running.is_none()
            && let Some(id) = self.queue.pop_front()
        {
            let Some(schedule) = self.schedules.get(id).cloned() else {
                continue;
            };
            self.history.start(id, Minute::now());
            let started = self.check_place(&schedule, cx).and_then(|()| {
                Stopper::new().map_err(|e| format!("実行の準備ができません（{e}）"))
            });
            match started {
                Ok(stopper) => self.start(schedule, stopper, cx),
                Err(e) => self.history.finish(id, Finished::failed(e)),
            }
            self.save_history();
        }
    }

    /// 予定を作ったあとで案件から外した場所では、実行しない
    fn check_place(&self, schedule: &Schedule, cx: &Context<Self>) -> Result<(), String> {
        let workspace = self.workspace.read(cx);
        let case = workspace.cases().get(schedule.case_id);
        let mut repos = case.iter().flat_map(|case| &case.repos);
        repos
            .any(|repo| {
                workspace
                    .locations_of(repo.id)
                    .any(|location| *location == schedule.plan.location)
            })
            .then_some(())
            .ok_or_else(|| {
                "作業場所が、この案件から外れています。予定を変えて、作業場所を選び直してください"
                    .into()
            })
    }

    fn start(&mut self, schedule: Schedule, stopper: Stopper, cx: &mut Context<Self>) {
        let id = schedule.id;
        self.running = Some((id, stopper.clone()));
        log::write("定時実行のプロンプトを始めた");
        // 長くかかるので、ほかの確認が使う裏のスレッドをふさがないよう、専用のものを作る
        let (done, finished) = async_channel::bounded(1);
        std::thread::spawn(move || done.send_blocking(schedule::run(&schedule.plan, &stopper)));
        cx.spawn(async move |this, cx| {
            let finished = finished.recv().await;
            this.update(cx, |state, cx| {
                log::write("定時実行のプロンプトが終わった");
                state.running = None;
                let finished = finished.unwrap_or_else(|_| {
                    Finished::failed("内部のエラーで止まりました。ログを確かめてください")
                });
                state.history.finish(id, finished);
                state.save_history();
                state.start_next(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}
