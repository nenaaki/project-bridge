//! つながりの図。タスク管理・GitHub・この PC の箱と、その間の線。

mod cards;
mod layout;
mod scene;
mod surface;

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    App, Bounds, Context, Div, Entity, ExternalPaths, Pixels, Point, Stateful, TitlebarOptions,
    Window, WindowBounds, WindowHandle, WindowOptions, div, prelude::*, px, size,
};

use super::drag::{Dragged, Item};
use super::forms::{CaseForms, FormsEvent, Picking};
use crate::cases::{Link, RepoRef};
use crate::claude::clients::Place;
use crate::local::Location;
use crate::state::AppState;
use crate::ui::knowledge::KnowledgeView;
use crate::ui::theme;
use crate::ui::widgets::{self, ask, link};
use cards::{Card, NAMING_ERROR, NAMING_HEIGHT, SHARE_HEIGHT, map_box};
use layout::{BOX_HEIGHT, COLUMN_GAP, Motion, Position};
use scene::{FOLDER_HEIGHT, Scene};

pub struct CaseMap {
    state: AppState,
    forms: Entity<CaseForms>,
    /// ドラッグしているもの
    dragging: Option<Item>,
    /// ドラッグしている図の箱の左上（選ぶ欄からのドラッグなら None）
    drag_start: Option<Position>,
    /// 押して選んだ、つなぐ元の箱
    connecting: Option<Item>,
    /// 押して選んだ線
    selected_link: Option<Link>,
    /// マウスの下にある線
    hovered_link: Option<Link>,
    /// 図の左上の、ウィンドウの中での位置（マウスの位置から線を探すため）
    map_origin: Rc<Cell<Point<Pixels>>>,
    /// 並べ直したときの箱の動き
    motion: Motion,
    /// 開いたナレッジの図のウィンドウ（作業場所ごと。開いている途中なら None）
    knowledge_windows: HashMap<Location, Option<WindowHandle<KnowledgeView>>>,
}

impl CaseMap {
    pub fn new(state: AppState, forms: Entity<CaseForms>, cx: &mut Context<Self>) -> Self {
        cx.observe(&state.workspace, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&state.github, |_, _, cx| cx.notify()).detach();
        cx.observe(&forms, |_, _, cx| cx.notify()).detach();
        cx.observe(&state.launch, |_, _, cx| cx.notify()).detach();
        cx.observe(&state.claude_code, |_, _, cx| cx.notify())
            .detach();
        cx.subscribe(&forms, |map, _, event, cx| match event {
            FormsEvent::Reset => {
                map.connecting = None;
                map.selected_link = None;
                cx.notify();
            }
            FormsEvent::DragStarted(item) => map.drag_started(item.clone(), None, cx),
        })
        .detach();
        Self {
            state,
            forms,
            dragging: None,
            drag_start: None,
            connecting: None,
            selected_link: None,
            hovered_link: None,
            map_origin: Rc::default(),
            motion: Motion::default(),
            knowledge_windows: HashMap::new(),
        }
    }

    /// ナレッジの図を、別のウィンドウで開く。開いていれば前に出す
    fn open_knowledge(&mut self, name: &str, place: &Location, cx: &mut Context<Self>) {
        match self.knowledge_windows.get(place) {
            Some(None) => return,
            Some(Some(window)) => {
                let shown = window.update(cx, |_, window, _| window.activate_window());
                if shown.is_ok() {
                    return;
                }
            }
            None => {}
        }
        let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(format!("ナレッジの図 ・ {name}").into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let location = place.clone();
        let task = cx.open_window(options, |_, cx| {
            cx.new(|cx| KnowledgeView::new(location, cx))
        });
        let place = place.clone();
        self.knowledge_windows.insert(place.clone(), None);
        cx.spawn(async move |map, cx| {
            let opened = task.await;
            map.update(cx, |map, cx| match opened {
                Ok(window) => {
                    map.knowledge_windows.insert(place, Some(window));
                }
                Err(e) => {
                    map.knowledge_windows.remove(&place);
                    let note = format!("ナレッジの図を開けません: {e}");
                    map.state
                        .workspace
                        .update(cx, |workspace, cx| workspace.set_note(Some(note), cx));
                }
            })
            .ok();
        })
        .detach();
    }

    /// ドラッグを始めた。`from` は、つかんだ図の箱の左上
    fn drag_started(&mut self, item: Item, from: Option<Position>, cx: &mut Context<Self>) {
        self.dragging = Some(item);
        self.drag_start = from;
        self.connecting = None;
        self.selected_link = None;
        cx.notify();
    }

    /// 案件に入れ（図の箱でなければ）、`target` とつなげるならつなぐ
    fn put(&mut self, dragged: &Dragged, target: Option<&Item>, cx: &mut Context<Self>) {
        let link = target.and_then(|target| dragged.item.link_to(target));
        if dragged.placed && link.is_none() {
            return;
        }
        let dragged = dragged.clone();
        self.state.workspace.update(cx, |workspace, cx| {
            workspace.edit_current(
                |cases, id| {
                    if !dragged.placed {
                        match dragged.item {
                            Item::Project(project) => cases.add_project(id, project),
                            Item::Repo(repo) => cases.add_repo(id, repo),
                            Item::Share(share) => {
                                cases.add_share(id, &share);
                            }
                        }
                    }
                    if let Some(link) = link {
                        cases.link(id, link);
                    }
                },
                cx,
            )
        });
    }

    /// 図の箱の上で放した
    fn dropped_on_item(&mut self, dragged: &Dragged, target: &Item, cx: &mut Context<Self>) {
        self.put(dragged, Some(target), cx);
    }

    /// 図の、箱のないところで放した
    fn dropped_on_map(&mut self, dragged: &Dragged, cx: &mut Context<Self>) {
        self.put(dragged, None, cx);
    }

    /// 箱を押した。1 つ目ならつなぐ元にし、2 つ目ならつなぐ
    fn item_clicked(&mut self, item: &Item, cx: &mut Context<Self>) {
        self.selected_link = None;
        match self.connecting.take() {
            Some(first) if first == *item => {}
            Some(first) if first.link_to(item).is_some() => {
                let first = Dragged {
                    item: first,
                    placed: true,
                };
                self.put(&first, Some(item), cx);
            }
            _ => self.connecting = Some(item.clone()),
        }
        cx.notify();
    }

    /// エクスプローラーなどからフォルダを落とした
    fn dropped_folders(
        &mut self,
        paths: &ExternalPaths,
        target: Option<RepoRef>,
        cx: &mut Context<Self>,
    ) {
        let paths = paths.paths().to_vec();
        self.state
            .workspace
            .update(cx, |workspace, cx| workspace.add_folders(paths, target, cx));
    }

    fn start_picking(&mut self, picking: Picking, window: &mut Window, cx: &mut Context<Self>) {
        self.forms
            .update(cx, |forms, cx| forms.start_picking(picking, window, cx));
    }

    /// 列の見出しと、足すボタン
    fn headers(&self, column_width: f32, cx: &Context<Self>) -> Div {
        let column = |title: &'static str, note: &'static str, add: Stateful<Div>| {
            div()
                .w(px(column_width))
                .flex_shrink_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .child(div().flex_1().child(title))
                        .child(add),
                )
                .child(widgets::text(note, theme::MUTED).text_xs())
        };
        div()
            .flex()
            .gap(px(COLUMN_GAP))
            .child(column(
                "タスク管理",
                "Backlog か GitHub の Issue",
                link(
                    "map-add-project",
                    "＋ 追加",
                    cx.listener(|map, _, window, cx| {
                        map.start_picking(Picking::Project, window, cx)
                    }),
                ),
            ))
            .child(column(
                "GitHub",
                "コードとナレッジ",
                link(
                    "map-add-repo",
                    "＋ 追加",
                    cx.listener(|map, _, window, cx| map.start_picking(Picking::Repo, window, cx)),
                ),
            ))
            .child(column(
                "この PC",
                "人によって場所が違うもの",
                link(
                    "map-add-share",
                    "＋ 共有フォルダ",
                    cx.listener(|map, _, _, cx| {
                        map.forms.update(cx, |forms, cx| forms.close(cx));
                        map.state
                            .workspace
                            .update(cx, |workspace, cx| workspace.choose_share(cx));
                    }),
                ),
            ))
    }

    /// タスク管理の列の箱（Backlog のプロジェクト、GitHub の Issue の順）
    fn add_task_boxes(
        &self,
        mut surface: Stateful<Div>,
        scene: &Scene,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let (case, map) = (scene.case, &scene.map);
        if scene.task_heights.is_empty() {
            let choose = link(
                "map-first-project",
                "選ぶ",
                cx.listener(|map, _, window, cx| map.start_picking(Picking::Project, window, cx)),
            );
            return surface.child(map_box(
                &map.projects[0],
                (map.column_width, BOX_HEIGHT),
                Card::missing(
                    "タスク管理が未設定",
                    "Backlog か GitHub の Issue を選んでください",
                    choose,
                ),
            ));
        }
        let count = case.projects.len();
        let (positions, issue_positions) = map.projects.split_at(count);
        let (heights, issue_heights) = scene.task_heights.split_at(count);
        let boxes = case.projects.iter().zip(positions).zip(heights);
        for (i, ((project, position), height)) in boxes.enumerate() {
            let card = self.project_card(i, case.id, project);
            let card = map_box(position, (map.column_width, *height), card);
            let item = Item::Project(project.clone());
            surface = surface.child(self.item_box(("map-project", i), card, item, cx));
        }
        let github = self.state.github.read(cx);
        let boxes = scene
            .issue_repos
            .iter()
            .zip(issue_positions)
            .zip(issue_heights);
        for (i, ((repo, position), height)) in boxes.enumerate() {
            let card = self.issue_card(i, case.id, repo, github.issues_of(repo.id));
            surface = surface.child(map_box(position, (map.column_width, *height), card));
        }
        surface
    }

    /// リポジトリの箱と、その作業場所の箱
    fn add_repo_boxes(
        &self,
        mut surface: Stateful<Div>,
        scene: &Scene,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let map = &scene.map;
        if scene.repos.is_empty() {
            let choose = link(
                "map-first-repo",
                "選ぶ",
                cx.listener(|map, _, window, cx| map.start_picking(Picking::Repo, window, cx)),
            );
            return surface.child(map_box(
                &map.repos[0],
                (map.column_width, BOX_HEIGHT),
                Card::missing(
                    "リポジトリが未設定",
                    "GitHub のリポジトリを選んでください",
                    choose,
                ),
            ));
        }
        let workspace = self.state.workspace.read(cx);
        for (i, (repo, position)) in scene.repos.iter().zip(&map.repos).enumerate() {
            let card = self.repo_card(i, scene.case, repo, cx);
            let card = map_box(position, (map.column_width, scene.repo_heights[i]), card);
            let item = Item::Repo(repo.repo.clone());
            surface = surface.child(self.item_box(("map-repo", i), card, item, cx));

            let folders = &map.folders[i];
            if repo.locations.is_empty() {
                let target = repo.repo.clone();
                let choose = link(
                    ("map-first-folder", i),
                    "選ぶ",
                    ask(&self.state.workspace, move |workspace, cx| {
                        workspace.choose_local(target.clone(), cx)
                    }),
                );
                let missing = map_box(
                    &folders[0],
                    (map.column_width, BOX_HEIGHT),
                    Card::missing(
                        "作業場所が未設定",
                        "この PC のクローンを選ぶか、落としてください",
                        choose,
                    ),
                );
                surface = surface.child(self.takes_folders(missing, repo.repo.clone(), cx));
            }
            for (k, (location, position)) in repo.locations.iter().zip(folders).enumerate() {
                let card = self.folder_card(
                    &format!("{i}-{k}"),
                    location,
                    workspace.local_info(location),
                    self.client_badge(&Place::of(location), cx),
                    self.state.launch.read(cx).editor_for(location),
                );
                surface = surface.child(map_box(position, (map.column_width, FOLDER_HEIGHT), card));
            }
        }
        surface
    }

    /// 共有フォルダの箱の高さ。変数名を入力している間は高くする
    fn share_height(&self, share: &str, cx: &App) -> f32 {
        let naming = self.forms.read(cx).share_name().map(|form| form.read(cx));
        match naming.filter(|form| form.share() == share) {
            Some(form) if form.has_error() => NAMING_HEIGHT + NAMING_ERROR,
            Some(_) => NAMING_HEIGHT,
            None => SHARE_HEIGHT,
        }
    }

    fn add_share_boxes(
        &self,
        mut surface: Stateful<Div>,
        scene: &Scene,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let map = &scene.map;
        let size = (map.column_width, BOX_HEIGHT);
        let naming = self.forms.read(cx).share_name();
        if scene.detached {
            let card = Card::unneeded(
                "原本とは切り離し済み",
                "ナレッジを正とするので、共有フォルダは不要",
            );
            surface = surface.child(map_box(&map.shares[0], size, card));
        } else if scene.shares.is_empty() {
            let card = Card::unneeded("共有フォルダは未設定", "原本を取り込む人だけ設定すればよい");
            surface = surface.child(map_box(&map.shares[0], size, card));
        }
        let workspace = self.state.workspace.read(cx);
        for (i, (share, position)) in scene.shares.iter().zip(&map.shares).enumerate() {
            let mut card = self.share_card(i, scene.case, share, workspace.share_found(share));
            let size = (map.column_width, scene.share_heights[i]);
            if let Some(form) = naming.filter(|form| form.read(cx).share() == share) {
                (card.detail_links, card.links) = (Vec::new(), Vec::new());
                // 文字を選ぶ操作が、箱をつかむ・押す操作にならないよう、ただの箱にする
                surface = surface.child(map_box(position, size, card).child(form.clone()));
                continue;
            }
            let card = map_box(position, size, card);
            let item = Item::Share(share.clone());
            surface = surface.child(self.item_box(("map-share", i), card, item, cx));
        }
        surface
    }
}

impl Render for CaseMap {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !cx.has_active_drag() {
            self.dragging = None;
        }
        let map = div().flex().flex_col().gap_2().overflow_hidden();
        let Some(case) = self.state.workspace.read(cx).current_case() else {
            return map;
        };
        let mut scene = Scene::new(
            case,
            self.state.workspace.read(cx),
            self.state.github.read(cx),
            |share| self.share_height(share, cx),
            window,
        );
        scene.move_boxes(&mut self.motion, window);
        let lines = scene.lines();
        // 線の上に出す「外す」は、箱より手前に描く
        let unlink = self.unlink_button(case.id, &lines, cx);
        let mut surface = self
            .map_surface(lines, scene.map.column_width, cx)
            .w(px(scene.width))
            .h(px(scene.map.height));
        surface = self.add_task_boxes(surface, &scene, cx);
        surface = self.add_repo_boxes(surface, &scene, cx);
        surface = self.add_share_boxes(surface, &scene, cx);
        map.child(widgets::text(self.map_hint(cx), theme::MUTED).text_xs())
            .child(self.headers(scene.map.column_width, cx))
            .child(surface.children(unlink))
    }
}
