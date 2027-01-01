//! 図の箱 1 つに出すもの（題・状態・バッジ・ボタン）と、その描き方。

use std::path::Path;

use gpui::{App, Context, Div, SharedString, Stateful, div, prelude::*, px, rgb};

use super::CaseMap;
use super::layout::{self, BOX_HEIGHT, Position};
use super::scene::RepoView;
use crate::cases::{Audience, Case, ProjectRef, RepoRef, ReportBasis, Usage};
use crate::claude::clients::Place;
use crate::github::issues::IssueFacts;
use crate::launch::Editor;
use crate::local::{LocalStatus, Location};
use crate::state::{Fact, LocalInfo};
use crate::ui::theme;
use crate::ui::widgets::{ask, badge, link};

/// 箱の左右の余白と枠（合計）
const BOX_PADDING: f32 = 26.;
/// バッジの文字の幅（全角・半角 1 文字）・左右の余白と枠・間・1 行分の高さ
const BADGE_CHAR: f32 = 12.;
const BADGE_ASCII: f32 = 8.;
const BADGE_PADDING: f32 = 18.;
const BADGE_GAP: f32 = 4.;
pub const BADGE_ROW: f32 = 26.;
/// 状態の下のボタン（`Card::detail_links`）の行の高さ
pub const LINK_ROW: f32 = 18.;
/// 共有フォルダの箱の高さ（変数名の行がある分、高くする）
pub const SHARE_HEIGHT: f32 = BOX_HEIGHT + LINK_ROW;
/// 変数名を入力している間の、共有フォルダの箱の高さと、断った理由を出すときに足す高さ
pub const NAMING_HEIGHT: f32 = 128.;
pub const NAMING_ERROR: f32 = 64.;

/// バッジの文字と色
pub type Badges = Vec<(SharedString, u32)>;

/// 図の箱 1 つに出すもの
pub struct Card {
    pub title: String,
    /// 題がパスか（長いときに、末尾のフォルダ名が残るよう先頭を省く）
    pub is_path: bool,
    pub detail: String,
    pub detail_color: u32,
    pub border: u32,
    /// 文字と色
    pub badges: Badges,
    /// 状態のすぐ下の行に出すボタン（ほかのボタンと並べると、狭い幅で切れるもの）
    pub detail_links: Vec<Stateful<Div>>,
    pub links: Vec<Stateful<Div>>,
}

impl Card {
    /// 足りないものを知らせる箱
    pub fn missing(title: &str, detail: &str, action: Stateful<Div>) -> Self {
        Self {
            title: title.into(),
            is_path: false,
            detail: detail.into(),
            detail_color: theme::NOTICE,
            border: theme::NOTICE,
            badges: Vec::new(),
            detail_links: Vec::new(),
            links: vec![action],
        }
    }

    /// 要らないので置いていないことを知らせる箱
    pub fn unneeded(title: &str, detail: &str) -> Self {
        Self {
            title: title.into(),
            is_path: false,
            detail: detail.into(),
            detail_color: theme::MUTED,
            border: theme::PANEL,
            badges: Vec::new(),
            detail_links: Vec::new(),
            links: Vec::new(),
        }
    }
}

/// 付けた使い方のバッジ。未設定のものは出さない
pub fn usage_badges(usage: &Usage) -> Badges {
    let audience = usage.audience.map(|audience| match audience {
        Audience::Own => ("閲覧: 自社", theme::MUTED),
        Audience::Partner => ("閲覧: 協力会社", theme::NOTICE),
        Audience::Customer => ("閲覧: 顧客", theme::NOTICE),
    });
    let ai_write = usage.ai_write.map(|allowed| {
        if allowed {
            ("AI 書き込み可", theme::OK)
        } else {
            ("AI 書き込み不可", theme::MUTED)
        }
    });
    let purposes = usage.purpose_labels().into_iter();
    audience
        .into_iter()
        .chain(ai_write)
        .chain(purposes.map(|label| (label, theme::BACKLOG)))
        .map(|(label, color)| (label.into(), color))
        .collect()
}

/// リポジトリの箱に出す、作業報告のもとにするもの（未設定なら出さない）
pub fn report_badges(case: &Case, repo_id: u64) -> Badges {
    if case.report_basis(repo_id) == Some(&ReportBasis::GithubIssues) {
        return vec![("作業報告: Issue".into(), theme::GITHUB)];
    }
    case.report_project(repo_id)
        .map(|p| (format!("作業報告: {}", p.key).into(), theme::BACKLOG))
        .into_iter()
        .collect()
}

/// バッジのおおよその幅（実際より狭く見積もると箱からはみ出すので、広めにする）
fn badge_width(label: &str) -> f32 {
    let chars = label.chars();
    let text: f32 = chars
        .map(|c| {
            if c.is_ascii() {
                BADGE_ASCII
            } else {
                BADGE_CHAR
            }
        })
        .sum();
    text + BADGE_PADDING
}

/// バッジがすべて収まる箱の高さ
pub fn box_height(badges: &[(SharedString, u32)], width: f32) -> f32 {
    let widths: Vec<f32> = badges.iter().map(|(label, _)| badge_width(label)).collect();
    let rows = layout::wrapped_rows(&widths, BADGE_GAP, width - BOX_PADDING);
    BOX_HEIGHT + rows as f32 * BADGE_ROW
}

/// Issue の箱のバッジ。誰でも読めることは、書く前に気づけるように出す
pub fn issue_badges(facts: Option<&IssueFacts>) -> Badges {
    let public = facts.is_some_and(|facts| facts.public);
    public
        .then(|| ("公開: 誰でも読める".into(), theme::NOTICE))
        .into_iter()
        .collect()
}

impl CaseMap {
    pub fn issue_card(
        &self,
        index: usize,
        case_id: u64,
        repo: &RepoRef,
        facts: Option<&Fact<IssueFacts>>,
    ) -> Card {
        let workspace = &self.state.workspace;
        let (text, detail_color) = match facts {
            Some(Some(Ok(IssueFacts { open: Some(n), .. }))) => {
                (format!("未完了 {n} 件"), theme::MUTED)
            }
            Some(Some(Ok(_))) => ("無効になっています".into(), theme::NOTICE),
            Some(Some(Err(e))) => (format!("取れませんでした: {e}"), theme::NG),
            Some(None) => ("確認しています…".into(), theme::MUTED),
            None => ("件数は未確認".into(), theme::MUTED),
        };
        let known = facts.and_then(Option::as_ref);
        let url = format!("https://github.com/{}/issues", repo.full_name);
        let repo_id = repo.id;
        Card {
            title: repo.full_name.clone(),
            is_path: false,
            detail: format!("GitHub の Issue ・ {text}"),
            detail_color,
            badges: issue_badges(known.and_then(|facts| facts.as_ref().ok())),
            border: theme::GITHUB,
            detail_links: Vec::new(),
            links: vec![
                link(("issues-open", index), "開く", move |_, _, cx| {
                    cx.open_url(&url)
                }),
                link(
                    ("issues-remove", index),
                    "外す",
                    ask(workspace, move |workspace, cx| {
                        workspace.edit(|cases| cases.remove_issues(case_id, repo_id), cx)
                    }),
                ),
            ],
        }
    }

    pub fn project_card(&self, index: usize, case_id: u64, project: &ProjectRef) -> Card {
        let forms = self.forms.clone();
        let workspace = &self.state.workspace;
        let url = format!("https://{}/projects/{}", project.space, project.key);
        let (edited, target) = (project.clone(), project.clone());
        Card {
            title: format!("{} {}", project.key, project.name),
            is_path: false,
            detail: format!("Backlog ・ {}", project.space),
            detail_color: theme::MUTED,
            badges: usage_badges(&project.usage),
            border: theme::BACKLOG,
            detail_links: Vec::new(),
            links: vec![
                link(("project-open", index), "開く", move |_, _, cx| {
                    cx.open_url(&url)
                }),
                link(
                    ("project-usage", index),
                    "使い方",
                    move |_, window, cx| {
                        forms.update(cx, |forms, cx| forms.start_usage(&edited, window, cx))
                    },
                ),
                link(
                    ("project-remove", index),
                    "外す",
                    ask(workspace, move |workspace, cx| {
                        workspace.edit(|cases| cases.remove_project(case_id, &target), cx)
                    }),
                ),
            ],
        }
    }

    pub fn repo_card(
        &self,
        index: usize,
        case: &Case,
        view: &RepoView,
        cx: &Context<Self>,
    ) -> Card {
        let workspace = &self.state.workspace;
        let case_id = case.id;
        let url = format!("https://github.com/{}", view.repo.full_name);
        let target = view.repo.clone();
        let repo_id = view.repo.id;
        let knowledge = view.knowledge.clone().map(|place| {
            let name = view.repo.full_name.clone();
            link(
                ("repo-knowledge", index),
                "ナレッジの図を開く",
                cx.listener(move |map, _, _, cx| map.open_knowledge(&name, &place, cx)),
            )
        });
        let mut links = vec![link(("repo-open", index), "開く", move |_, _, cx| {
            cx.open_url(&url)
        })];
        if !view.locations.is_empty() {
            links.push(link(
                ("repo-folder", index),
                "＋ 作業場所",
                ask(workspace, move |workspace, cx| {
                    workspace.choose_local(target.clone(), cx)
                }),
            ));
        }
        links.push(link(
            ("repo-report", index),
            "作業報告",
            ask(&self.forms, move |forms, cx| {
                forms.start_report(repo_id, cx)
            }),
        ));
        links.push(link(
            ("repo-remove", index),
            "外す",
            ask(workspace, move |workspace, cx| {
                workspace.edit(|cases| cases.remove_repo(case_id, repo_id), cx)
            }),
        ));
        Card {
            title: view.repo.full_name.clone(),
            is_path: false,
            detail: view.detail.clone(),
            detail_color: theme::MUTED,
            border: theme::GITHUB,
            badges: report_badges(case, repo_id),
            detail_links: knowledge.into_iter().collect(),
            links,
        }
    }

    pub fn folder_card(
        &self,
        id: &str,
        location: &Location,
        info: Option<&LocalInfo>,
        client: (SharedString, u32),
        editor: Option<&Editor>,
    ) -> Card {
        let state = self.state.clone();
        let workspace = &self.state.workspace;
        let (detail, detail_color) = match info.map(|info| &info.status) {
            None => ("確認しています…".to_string(), theme::MUTED),
            Some(status) => (
                status.message(),
                match status {
                    LocalStatus::Ready(state) if state.changes == 0 => theme::OK,
                    LocalStatus::Ready(_) => theme::NOTICE,
                    LocalStatus::WslStopped => theme::MUTED,
                    LocalStatus::Error(_) => theme::NG,
                },
            ),
        };
        // 長いパスは先頭を省くので、WSL かどうかは題に入れず、状態の前に出す
        let (title, detail) = match location {
            Location::Windows { path } => (path.clone(), detail),
            Location::Wsl { path, .. } if detail.starts_with("WSL") => (path.clone(), detail),
            Location::Wsl { path, .. } => (path.clone(), format!("WSL ・ {detail}")),
        };
        let link_id = |name: &str| SharedString::from(format!("folder-{name}-{id}"));
        let (open, recheck, remove) = (location.clone(), location.clone(), location.clone());
        let (claude_at, editor_at) = (location.clone(), location.clone());
        let editor = editor.map(|editor| {
            link(
                link_id("editor"),
                format!("{} で開く", editor.name),
                ask(&state.launch, move |launch, cx| {
                    launch.open_editor(editor_at.clone(), cx)
                }),
            )
        });
        let claude = link(
            link_id("claude"),
            "Claude Code で開く",
            ask(&state.launch, move |launch, cx| {
                launch.open_claude(claude_at.clone(), cx)
            }),
        );
        Card {
            title,
            is_path: true,
            detail,
            detail_color,
            border: theme::PC,
            badges: vec![client],
            detail_links: std::iter::once(claude).chain(editor).collect(),
            links: vec![
                link(link_id("open"), "フォルダ", move |_, _, cx| {
                    cx.open_with_system(&open.windows_path())
                }),
                link(link_id("recheck"), "再確認", move |_, _, cx| {
                    state.workspace.update(cx, |workspace, cx| {
                        workspace.check_local(recheck.clone(), true, cx)
                    });
                    state
                        .claude_code
                        .update(cx, |code, cx| code.recheck(Place::of(&recheck), cx));
                }),
                link(
                    link_id("remove"),
                    "外す",
                    ask(workspace, move |workspace, cx| {
                        workspace.remove_local(&remove, cx)
                    }),
                ),
            ],
        }
    }

    pub fn share_card(&self, index: usize, case: &Case, share: &str, found: Option<bool>) -> Card {
        let forms = self.forms.clone();
        let case_id = case.id;
        let workspace = &self.state.workspace;
        let (detail, detail_color) = match found {
            None => ("確認しています…", theme::MUTED),
            Some(true) => ("共有フォルダ ・ あり", theme::OK),
            Some(false) => ("共有フォルダ ・ この PC に見つかりません", theme::NOTICE),
        };
        let name = case.share_name(share).map_or_else(
            || "＋ 変数名を付ける".to_string(),
            |name| format!("変数名: {name}"),
        );
        let [open, remove, named] = [(); 3].map(|()| share.to_string());
        Card {
            title: share.to_string(),
            is_path: true,
            detail: detail.into(),
            detail_color,
            border: theme::PC,
            badges: Vec::new(),
            detail_links: vec![link(("share-name", index), name, move |_, _, cx| {
                forms.update(cx, |forms, cx| forms.start_share_name(&named, cx))
            })],
            links: vec![
                link(("share-open", index), "開く", move |_, _, cx| {
                    cx.open_with_system(Path::new(&open))
                }),
                link(
                    ("share-remove", index),
                    "外す",
                    ask(workspace, move |workspace, cx| {
                        workspace.edit(|cases| cases.remove_share(case_id, &remove), cx)
                    }),
                ),
            ],
        }
    }

    /// 作業場所の箱に出す、その場所の Claude Code から project-bridge を使えるか
    pub fn client_badge(&self, place: &Place, cx: &App) -> (SharedString, u32) {
        let status = self.state.claude_code.read(cx).status_of(place);
        let (text, color) = match status {
            Some(status) => (status.short(), theme::of_state(status.is_ok())),
            None => ("確認中", theme::MUTED),
        };
        let label = format!("project-bridge: {text}（{}）", place.name());
        (label.into(), color)
    }
}

/// 図の箱
pub fn map_box(position: &Position, (width, height): (f32, f32), card: Card) -> Div {
    let badges = (!card.badges.is_empty()).then(|| {
        let badges = card.badges.into_iter();
        div()
            .flex()
            .flex_wrap()
            .gap(px(BADGE_GAP))
            .py(px(2.))
            .children(badges.map(|(label, color)| badge(label, color)))
    });
    let mut links = div().flex().gap_3().text_xs();
    for link in card.links {
        links = links.child(link);
    }
    div()
        .absolute()
        .left(px(position.x))
        .top(px(position.y))
        .w(px(width))
        .h(px(height))
        .flex()
        .flex_col()
        .justify_center()
        .px_3()
        .overflow_hidden()
        .rounded_md()
        .border_1()
        .border_color(rgb(card.border))
        .bg(rgb(theme::INPUT))
        .child(
            div()
                .truncate()
                .when(card.is_path, |title| title.text_ellipsis_start())
                .text_sm()
                .child(SharedString::from(card.title)),
        )
        .child(
            div()
                .truncate()
                .text_xs()
                .text_color(rgb(card.detail_color))
                .child(SharedString::from(card.detail)),
        )
        .when(!card.detail_links.is_empty(), |card_box| {
            card_box.child(div().flex().gap_3().children(card.detail_links))
        })
        .children(badges)
        .child(links)
}
