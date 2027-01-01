//! ナレッジのつながりの図。リポジトリの箱から、別のウィンドウで開く。
//!
//! 出すのは、つながりの有無と本数だけ。足りない・直すべきといった評価はしない。

mod diagram;

use std::cmp::Reverse;
use std::collections::HashSet;
use std::ops::Range;

use gpui::{
    AnyElement, App, Context, Div, Entity, SharedString, Subscription, Window, div, prelude::*, px,
    rgb, size, uniform_list,
};
use ultra_tree_view::{
    Direction, EdgeFlow, EdgeLook, LayoutOptions, NodeId, NodeSizing, NodeState, Tree, TreeEvent,
    TreeStyle, TreeView,
};

use super::theme;
use super::widgets::{ask, button, chip, link, text};
use crate::knowledge::{Links, Place};
use crate::local::Location;
use crate::state::KnowledgeState;
use diagram::{Item, KnowledgeMap, Line};

/// 指すか選んだものから見て、それを挙げているもの・それが挙げているもの・その両方の色
const FROM: u32 = 0xff9f43;
const TO: u32 = 0x4cc9f0;
const BOTH: u32 = 0xc9a0ff;

/// ページがこの数までなら、最初からすべてのフォルダを開く
const OPEN_LIMIT: usize = 60;
/// 一覧で選んだとき、これより縮めていたら元の大きさに戻す
const READABLE: f32 = 0.7;
const ROW_HEIGHT: f32 = 46.;

/// 一覧の 1 行
#[derive(Clone)]
enum Row {
    /// 見出しと、その色
    Title(SharedString, u32),
    Page {
        id: NodeId,
        title: SharedString,
        detail: SharedString,
    },
}

/// 図のウィンドウの中身
pub struct KnowledgeView {
    state: Entity<KnowledgeState>,
    view: Entity<TreeView<Item>>,
    /// 読めるまでは None
    map: Option<KnowledgeMap>,
    /// 開いているフォルダ。外側が閉じていれば、図には出ない
    open: HashSet<NodeId>,
    selected: Option<NodeId>,
    /// すべてのページ（つながりの多い順）
    pages: Vec<Row>,
    /// 選んだページとつながるページ
    neighbors: Vec<Row>,
    summary: SharedString,
    _events: Subscription,
}

impl KnowledgeView {
    pub fn new(location: Location, cx: &mut Context<Self>) -> Self {
        let state = cx.new(|cx| KnowledgeState::new(location, cx));
        cx.observe(&state, |view, _, cx| view.loaded(cx)).detach();
        let view = cx.new(|cx| {
            TreeView::new(Tree::new(), card, cx)
                .sizing(NodeSizing::Fixed(size(px(200.), px(48.))))
                .options(LayoutOptions {
                    direction: Direction::LeftRight,
                    node_gap: 20.,
                    layer_gap: 60.,
                    wrap_isolated: true,
                    ..LayoutOptions::default()
                })
                .style(TreeStyle {
                    parent_color: rgb(FROM).into(),
                    child_color: rgb(TO).into(),
                    both_color: rgb(BOTH).into(),
                    ..TreeStyle::default()
                })
                .plain_color(|item| rgb(item.color).into())
                .draggable(false)
        });
        let events = cx.subscribe(&view, |this, view, event, cx| {
            let TreeEvent::Clicked(id) = *event else {
                return;
            };
            match view.read(cx).tree().get(id).map(|item| item.is_page) {
                Some(true) => this.select((this.selected != Some(id)).then_some(id), cx),
                Some(false) => this.toggle(id, cx),
                None => {}
            }
        });
        Self {
            state,
            view,
            map: None,
            open: HashSet::new(),
            selected: None,
            pages: Vec::new(),
            neighbors: Vec::new(),
            summary: "".into(),
            _events: events,
        }
    }

    /// 読んだものから図を作る。読み直したときは、開いていたフォルダを引き継ぐ
    fn loaded(&mut self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let Some(Ok(Some(links))) = state.links() else {
            self.map = None;
            cx.notify();
            return;
        };
        let mut map = KnowledgeMap::new(links);
        let first = self.map.is_none();
        if let Some(old) = &self.map {
            let open = old
                .folders()
                .iter()
                .filter(|(_, id)| self.open.contains(id));
            let open = open.filter_map(|(path, _)| map.folders().get(path));
            self.open = open.copied().collect();
            map.set_hidden(old.hidden().clone());
        } else {
            self.open.clear();
            if links.pages.len() <= OPEN_LIMIT {
                self.open.extend(map.folders().values());
            }
        }
        // 番号は読み直すと変わるので、選んでいたページは外す
        self.selected = None;
        self.map = Some(map);
        self.show_counts(cx);
        self.show(cx);
        if first {
            self.view.update(cx, |view, cx| view.zoom_to_fit(cx));
        }
    }

    /// 出しているつながりを数え、左の一覧と要約を作り直す
    fn show_counts(&mut self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let (Some(map), Some(Ok(Some(links)))) = (&self.map, state.links()) else {
            return;
        };
        let counts = map.counts();
        let mut pages: Vec<(usize, Row)> = map
            .pages
            .iter()
            .zip(&links.pages)
            .map(|(&id, page)| {
                let (to, from) = counts.get(&id).copied().unwrap_or_default();
                let row = Row::Page {
                    id,
                    title: page.title.clone().into(),
                    detail: format!("挙げている {to}・挙げられている {from}　{}", page.inner)
                        .into(),
                };
                (to + from, row)
            })
            .collect();
        pages.sort_by_key(|(count, _)| Reverse(*count));
        self.pages = pages.into_iter().map(|(_, row)| row).collect();
        let alone = links.pages.len() - counts.len();
        self.summary = summary(links, map.visible_count(), alone).into();
    }

    /// 隠す種類を変える。並びが大きく変わるので、全体が見えるようにする
    fn hide(&mut self, change: impl FnOnce(&mut HashSet<Place>), cx: &mut Context<Self>) {
        let Some(map) = &mut self.map else {
            return;
        };
        let mut hidden = map.hidden().clone();
        change(&mut hidden);
        map.set_hidden(hidden);
        self.show_counts(cx);
        self.show(cx);
        self.view.update(cx, |view, cx| view.zoom_to_fit(cx));
    }

    fn hide_all(&mut self, cx: &mut Context<Self>) {
        let places = self.map.iter().flat_map(|map| map.places());
        let places: Vec<Place> = places.map(|(place, _)| place.clone()).collect();
        self.hide(|hidden| hidden.extend(places), cx);
    }

    /// 開き方と選んだページに合わせて、図を作り直す
    fn show(&mut self, cx: &mut Context<Self>) {
        let Some(map) = &self.map else {
            return;
        };
        self.neighbors = self.selected.map_or_else(Vec::new, |id| neighbors(map, id));
        let diagram = map.diagram(&self.open, self.selected);
        let looks = diagram.lines.iter();
        let looks = looks.map(|(link, line)| (*link, line_look(line))).collect();
        let boxes: HashSet<NodeId> = diagram.frames.values().copied().collect();
        let colors = boxes
            .into_iter()
            .filter_map(|id| Some((id, rgb(map.get(id)?.color).into())))
            .collect();
        let selected = self.selected;
        self.view.update(cx, |view, cx| {
            view.update_tree(|tree| *tree = diagram.tree, cx);
            view.set_frames(diagram.frames, cx);
            view.set_frame_colors(colors, cx);
            view.set_edge_looks(looks, cx);
            view.highlight(selected, cx);
        });
        cx.notify();
    }

    /// フォルダをその場で開閉する。押した箱は動かさない
    fn toggle(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if !self.open.remove(&id) {
            self.open.insert(id);
        }
        self.show(cx);
        self.view.update(cx, |view, cx| view.keep_still(id, cx));
    }

    fn open_all(&mut self, open: bool, cx: &mut Context<Self>) {
        self.open.clear();
        if let Some(map) = self.map.as_ref().filter(|_| open) {
            self.open.extend(map.folders().values());
        }
        self.show(cx);
        self.view.update(cx, |view, cx| view.zoom_to_fit(cx));
    }

    /// 図の中で押したページを選ぶ。見える位置は変えない
    fn select(&mut self, page: Option<NodeId>, cx: &mut Context<Self>) {
        self.selected = page;
        self.show(cx);
    }

    /// 一覧で選んだページを、囲むフォルダを開いて見せる
    fn go(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if let Some(map) = &self.map {
            self.open.extend(map.around(id));
        }
        self.select(Some(id), cx);
        self.view.update(cx, |view, cx| {
            // 縮めたままでは、選んだものを読めない
            if view.zoom() < READABLE {
                view.set_zoom(1., cx);
            }
            view.reveal(id, cx);
        });
    }

    /// 選んだページのファイルを、関連付けられたアプリで開く
    fn open_file(&self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let page = self.map.as_ref().zip(self.selected).and_then(|(map, id)| {
            let index = map.pages.iter().position(|page| *page == id)?;
            match state.links() {
                Some(Ok(Some(links))) => links.pages.get(index),
                _ => None,
            }
        });
        if let Some(page) = page {
            let root = state.location().windows_path();
            let path = root.join(page.path.replace('/', "\\"));
            cx.open_with_system(&path);
        }
    }

    fn render_rows(rows: &[Row], selected: Option<NodeId>, cx: &Context<Self>) -> Vec<AnyElement> {
        let rows = rows.iter().enumerate();
        rows.map(|(index, row)| match row {
            Row::Title(title, color) => text(title.clone(), *color)
                .h(px(ROW_HEIGHT))
                .px_3()
                .flex()
                .items_center()
                .into_any_element(),
            Row::Page { id, title, detail } => {
                let id = *id;
                div()
                    .id(index)
                    .h(px(ROW_HEIGHT))
                    .w_full()
                    .px_3()
                    .py_1()
                    .cursor_pointer()
                    .hover(|row| row.bg(rgb(theme::OVER)))
                    .when(selected == Some(id), |row| row.bg(rgb(theme::OVER)))
                    .child(div().truncate().child(title.clone()))
                    .child(text(detail.clone(), theme::MUTED).truncate().text_xs())
                    .on_click(cx.listener(move |view, _, _, cx| view.go(id, cx)))
                    .into_any_element()
            }
        })
        .collect()
    }

    /// 左右の一覧の欄
    fn column(width: f32, header: impl IntoElement, list: impl IntoElement) -> Div {
        div()
            .w(px(width))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(rgb(theme::INPUT))
            .child(div().px_3().py_2().child(header))
            .child(list)
    }

    /// つながりの種類ごとの、表示の切り替え
    fn places(&self, map: &KnowledgeMap, cx: &Context<Self>) -> Div {
        let chips = map.places().into_iter().enumerate();
        let chips = chips.map(|(index, (place, count))| {
            let on = !map.hidden().contains(place);
            let mark = if on { "✓" } else { "　" };
            let label = format!("{mark} {} {count}", place_name(place));
            let place = place.clone();
            chip(("place", index), label, on).on_click(cx.listener(move |view, _, _, cx| {
                let place = place.clone();
                view.hide(
                    |hidden| {
                        if !hidden.remove(&place) {
                            hidden.insert(place);
                        }
                    },
                    cx,
                )
            }))
        });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(text("つながりの種類", theme::MUTED).text_xs())
            .children(chips)
            .child(link(
                "show-places",
                "すべて表示",
                cx.listener(|view, _, _, cx| view.hide(HashSet::clear, cx)),
            ))
            .child(link(
                "hide-places",
                "すべて隠す",
                cx.listener(|view, _, _, cx| view.hide_all(cx)),
            ))
    }

    fn toolbar(&self, cx: &Context<Self>) -> Div {
        let legend = [
            ("それを挙げているもの", FROM),
            ("それが挙げているもの", TO),
            ("両方", BOTH),
        ];
        let note = |note: SharedString| text(note, theme::MUTED).text_xs();
        div()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(button(
                        "open-all",
                        "全部開く",
                        cx.listener(|view, _, _, cx| view.open_all(true, cx)),
                    ))
                    .child(button(
                        "close-all",
                        "全部閉じる",
                        cx.listener(|view, _, _, cx| view.open_all(false, cx)),
                    ))
                    .child(button(
                        "fit",
                        "全体を収める",
                        ask(&self.view, |view, cx| view.zoom_to_fit(cx)),
                    ))
                    .child(button(
                        "actual",
                        "100%",
                        ask(&self.view, |view, cx| view.set_zoom(1., cx)),
                    ))
                    .child(button(
                        "reload",
                        "読み直す",
                        ask(&self.state, |state, cx| state.load(cx)),
                    )),
            )
            .children(self.map.as_ref().map(|map| self.places(map, cx)))
            .child(note(self.summary.clone()))
            .child(note(
                "線は、左のページが右のページを挙げていることを示します。数字は束ねた本数、「逆」は右が左を挙げているもので、\
                 逆だけの線は破線です。箱を押すと開閉し、Ctrl＋ホイールで拡大・縮小します。"
                    .into(),
            ))
            .child(
                note("指すか選んだものから見て".into())
                    .flex()
                    .gap_2()
                    .children(legend.map(|(name, color)| text(format!("■ {name}"), color))),
            )
    }
}

/// 種類の名前。独自の項目の意味は案件ごとに違うので、名前をそのまま出す
fn place_name(place: &Place) -> &str {
    match place {
        Place::Body => "本文のリンク",
        Place::Key(name) => name,
    }
}

/// 数えればわかること
fn summary(links: &Links, visible: usize, alone: usize) -> String {
    let total = links.links.len();
    let (count, none) = if visible == total {
        (format!("{total} 本"), "つながりのない")
    } else {
        let count = format!("{total} 本のうち {visible} 本を表示");
        (count, "表示中のつながりがない")
    };
    let mut summary = format!(
        "{} ・ {} ページ ・ つながり {count} ・ {none}ページ {alone}",
        if links.root.is_empty() {
            "."
        } else {
            &links.root
        },
        links.pages.len(),
    );
    if let Some((path, target)) = links.missing.first() {
        let count = links.missing.len();
        summary += &format!(" ・ 先が見つからないリンク {count}（{path} → {target}");
        summary += if count > 1 { " など）" } else { "）" };
    }
    summary
}

/// 選んだページとつながるページを、向きごとに並べる
fn neighbors(map: &KnowledgeMap, id: NodeId) -> Vec<Row> {
    let (to, from) = map.neighbors(id);
    [
        ("このページが挙げている", TO, to),
        ("このページを挙げている", FROM, from),
    ]
    .into_iter()
    .flat_map(|(title, color, pages)| {
        let title = Row::Title(format!("{title} {}", pages.len()).into(), color);
        let pages = pages.into_iter().filter_map(|(id, places)| {
            let item = map.get(id)?;
            let places: Vec<&str> = places.iter().map(place_name).collect();
            Some(Row::Page {
                id,
                title: item.title.clone().into(),
                detail: format!("{} ・ {}", places.join("、"), item.detail).into(),
            })
        });
        std::iter::once(title).chain(pages).collect::<Vec<_>>()
    })
    .collect()
}

/// 束ねた線の見た目。図の上で左右が入れ替わったときは、数え方も入れ替える
fn line_look(line: &Line) -> EdgeLook {
    let count = line.forward + line.reverse;
    let look = |forward: usize, reverse: usize| EdgeLook {
        width: Some(px((1.5 + (count as f32).log2() * 0.6).min(5.))),
        dashed: forward == 0,
        label: match (forward, reverse) {
            (1, 0) => None,
            (forward, 0) => Some(forward.to_string().into()),
            (0, reverse) => Some(format!("逆 {reverse}").into()),
            (forward, reverse) => Some(format!("{forward}・逆 {reverse}").into()),
        },
        ..EdgeLook::default()
    };
    EdgeLook {
        flow: match (line.forward, line.reverse) {
            (_, 0) => EdgeFlow::Forward,
            (0, _) => EdgeFlow::Backward,
            _ => EdgeFlow::Both,
        },
        reversed: Some(Box::new(look(line.reverse, line.forward))),
        ..look(line.forward, line.reverse)
    }
}

/// 図の箱 1 つ
fn card(state: NodeState<Item>, _: &mut Window, _: &mut App) -> AnyElement {
    let item = state.value;
    let mark = match (item.is_page, state.is_frame) {
        (true, _) => "",
        (_, true) => "▾ ",
        _ => "▸ ",
    };
    let (border, background) = match (item.selected, item.is_page) {
        (true, _) => (theme::TEXT, theme::OVER),
        (_, true) => (theme::LINE, theme::PANEL),
        // 開けるフォルダは、ページと見分けられるように色で囲む
        _ => (item.color, theme::INPUT),
    };
    div()
        .size_full()
        .flex()
        .rounded_md()
        .overflow_hidden()
        .cursor_pointer()
        .border_1()
        .border_color(rgb(border))
        .bg(rgb(background))
        .child(
            div()
                .w(px(if item.is_page { 4. } else { 10. } * state.zoom))
                .h_full()
                .flex_none()
                .bg(rgb(item.color)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .px_2()
                .py_1()
                .child(div().truncate().child(format!("{mark}{}", item.title)))
                .child(text(item.detail.clone(), theme::MUTED).truncate().text_xs()),
        )
        .into_any_element()
}

impl Render for KnowledgeView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .size_full()
            .flex()
            .bg(rgb(theme::BG))
            .text_color(rgb(theme::TEXT))
            .text_sm();
        if self.map.is_none() {
            let (message, color) = match self.state.read(cx).links() {
                None => ("ナレッジを読んでいます…".to_string(), theme::MUTED),
                Some(Err(e)) => (format!("ナレッジを読めませんでした: {e}"), theme::NG),
                Some(Ok(_)) => ("ナレッジが見つかりません".to_string(), theme::NOTICE),
            };
            return root.child(text(message, color).p_6());
        }
        let list = |name, count, rows: fn(&Self, Range<usize>) -> &[Row]| {
            let rows = cx.processor(move |view: &mut Self, range, _, cx| {
                Self::render_rows(rows(view, range), view.selected, cx)
            });
            uniform_list(name, count, rows).flex_1()
        };
        let pages = list("pages", self.pages.len(), |view, range| &view.pages[range]);
        let neighbors = list("neighbors", self.neighbors.len(), |view, range| {
            &view.neighbors[range]
        });
        root.child(Self::column(320., "ページ（つながりの多い順）", pages))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(self.toolbar(cx))
                    .child(div().flex_1().min_h_0().child(self.view.clone())),
            )
            .when(self.selected.is_some(), |root| {
                let header = div()
                    .flex()
                    .justify_between()
                    .child("選んだページのつながり")
                    .child(link(
                        "open-file",
                        "ファイルを開く",
                        cx.listener(|view, _, _, cx| view.open_file(cx)),
                    ));
                root.child(Self::column(300., header, neighbors))
            })
    }
}
