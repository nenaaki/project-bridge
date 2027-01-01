//! 予定を足すか、変える欄。「決定」を押すまでは保存しない。

use gpui::{
    App, Context, Div, Entity, EventEmitter, SharedString, Window, div, prelude::*, px, rgb,
};

use crate::local::Location;
use crate::schedule::clock::{self, WEEKDAYS};
use crate::schedule::{Plan, Schedule};
use crate::state::AppState;
use crate::ui::text_input::{InputEvent, TextInput};
use crate::ui::theme;
use crate::ui::widgets::{button, chip, text};

/// 欄の用が済んだ（決めた・やめた）
pub struct Done;

pub struct ScheduleForm {
    state: AppState,
    pub case_id: u64,
    /// 変える予定（足すときは None）
    id: Option<u64>,
    name: Entity<TextInput>,
    prompt: Entity<TextInput>,
    time: Entity<TextInput>,
    location: Option<Location>,
    days: [bool; 7],
    start_wsl: bool,
    error: Option<String>,
}

impl EventEmitter<Done> for ScheduleForm {}

impl ScheduleForm {
    pub fn new(
        state: AppState,
        case_id: u64,
        schedule: Option<&Schedule>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let plan = schedule.map(|s| &s.plan);
        // 最後に作ったものが、キー入力を受ける
        let time = plan.map_or("09:00".into(), |plan| clock::time_label(plan.time));
        let time = Self::input(TextInput::new("09:00", cx), &time, window, cx);
        let prompt = TextInput::new("頼むこと（例: 期限の近い課題をまとめて）", cx).multiline();
        let prompt = Self::input(prompt, plan.map_or("", |plan| &plan.prompt), window, cx);
        let name = TextInput::new("予定の名前（例: 朝のまとめ）", cx);
        let name = Self::input(name, plan.map_or("", |plan| &plan.name), window, cx);
        let places = places(&state, case_id, cx);
        Self {
            location: match plan {
                // 案件から外れた場所は、選び直してもらう
                Some(plan) => places.into_iter().find(|place| *place == plan.location),
                None => places.into_iter().next(),
            },
            days: plan.map_or([false, true, true, true, true, true, false], |plan| {
                plan.days
            }),
            start_wsl: plan.is_some_and(|plan| plan.start_wsl),
            id: schedule.map(|s| s.id),
            state,
            case_id,
            name,
            prompt,
            time,
            error: None,
        }
    }

    fn input(
        input: TextInput,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TextInput> {
        let input = cx.new(|_| input);
        input.update(cx, |input, cx| input.start(value, window, cx));
        cx.subscribe(&input, |form, _, event, cx| match event {
            InputEvent::Changed => {}
            InputEvent::Submitted => form.finish(cx),
            InputEvent::Cancelled => cx.emit(Done),
        })
        .detach();
        input
    }

    fn plan(&self, cx: &App) -> Result<Plan, String> {
        let location = self.location.clone().ok_or("作業場所を選んでください")?;
        Plan {
            name: self.name.read(cx).value().into(),
            prompt: self.prompt.read(cx).value().into(),
            start_wsl: self.start_wsl && matches!(location, Location::Wsl { .. }),
            location,
            days: self.days,
            time: clock::parse_time(self.time.read(cx).value())?,
        }
        .check()
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        match self.plan(cx) {
            Ok(plan) => {
                let (id, case_id) = (self.id, self.case_id);
                self.state
                    .schedules
                    .update(cx, |state, cx| state.put(id, case_id, plan, cx));
                cx.emit(Done);
            }
            Err(e) => {
                self.error = Some(e);
                cx.notify();
            }
        }
    }

    fn locations(&self, cx: &Context<Self>) -> Div {
        let places = places(&self.state, self.case_id, cx);
        let mut chips = div().flex().flex_wrap().gap_2();
        for (i, place) in places.into_iter().enumerate() {
            let on = self.location.as_ref() == Some(&place);
            chips = chips.child(chip(("schedule-place", i), place.label(), on).on_click(
                cx.listener(move |form, _, _, cx| {
                    form.location = Some(place.clone());
                    cx.notify();
                }),
            ));
        }
        chips
    }

    fn days(&self, cx: &Context<Self>) -> Div {
        let mut chips = div().flex().flex_wrap().gap_2();
        for (i, name) in WEEKDAYS.into_iter().enumerate() {
            chips = chips.child(chip(("schedule-day", i), name, self.days[i]).on_click(
                cx.listener(move |form, _, _, cx| {
                    form.days[i] = !form.days[i];
                    cx.notify();
                }),
            ));
        }
        chips
    }
}

/// 案件の作業場所
pub fn places(state: &AppState, case_id: u64, cx: &App) -> Vec<Location> {
    let workspace = state.workspace.read(cx);
    let case = workspace.cases().get(case_id);
    let repos = case.iter().flat_map(|case| &case.repos);
    repos
        .flat_map(|repo| workspace.locations_of(repo.id))
        .cloned()
        .collect()
}

impl Render for ScheduleForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let row = |label: &'static str, content: Div| {
            let label = text(label, theme::MUTED).w(px(110.)).flex_shrink_0();
            div()
                .flex()
                .gap_2()
                .child(label.py_1().text_sm())
                .child(content.flex_1().min_w_0())
        };
        let wsl = matches!(self.location, Some(Location::Wsl { .. }));
        let start_wsl = wsl.then(|| {
            let label = "止まっている WSL を起動する";
            let chip = chip("schedule-wsl", label, self.start_wsl).on_click(cx.listener(
                |form, _, _, cx| {
                    form.start_wsl = !form.start_wsl;
                    cx.notify();
                },
            ));
            row("WSL", div().flex().child(chip))
        });
        let note = "できることは、作業場所の Claude Code の設定に従います。設定で許可した操作は、コマンドの実行や外部への書き込みも、確かめずに行います。許可していない操作は断ります。課題などを読ませるときは、他人の書いた文面に影響されることがあるので、許可する操作を絞ってください。";
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme::NOTICE))
            .child(row("名前", div().child(self.name.clone())))
            .child(row("プロンプト", div().child(self.prompt.clone())))
            .child(row("作業場所", self.locations(cx)))
            .children(start_wsl)
            .child(row("曜日", self.days(cx)))
            .child(row(
                "時刻",
                div().child(div().w(px(90.)).child(self.time.clone())),
            ))
            .child(text(note, theme::NOTICE).text_xs())
            .children(
                self.error
                    .clone()
                    .map(|e| text(SharedString::from(e), theme::NG).text_sm()),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(button(
                        "schedule-ok",
                        "決定",
                        cx.listener(|form, _, _, cx| form.finish(cx)),
                    ))
                    .child(button(
                        "schedule-cancel",
                        "やめる",
                        cx.listener(|_, _, _, cx| cx.emit(Done)),
                    )),
            )
    }
}
