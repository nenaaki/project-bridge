//! 案件の図で、箱をつかんでつなぐ・入れる・移す操作。
//!
//! GPUI は、受け取れない相手に落としても（`can_drop` が false でも）ドラッグを終わらせ、
//! 外側の要素にも渡さない。そのため、どの箱も受け取り、何をするかをここで決める。

use std::path::{Path, PathBuf};

use gpui::{
    Context, ExternalPaths, Pixels, Point, Render, SharedString, Window, div, prelude::*, rgb,
};

use crate::cases::{Link, ProjectLink, ProjectRef, RepoRef, ShareLink};
use crate::local_repos::{self, Location};
use crate::{COLOR_FOCUS, COLOR_INPUT, COLOR_TEXT, MainView};

/// 図の箱のうち、つなげられるもの
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Project(ProjectRef),
    Repo(RepoRef),
    Share(String),
}

impl Item {
    pub fn label(&self) -> String {
        match self {
            Self::Project(project) => format!("{} {}", project.key, project.name),
            Self::Repo(repo) => repo.full_name.clone(),
            Self::Share(share) => {
                let name = Path::new(share).file_name();
                name.map_or(share.clone(), |n| n.to_string_lossy().into_owned())
            }
        }
    }

    /// 2 つの箱をつなぐ線（つなげない組なら None）
    pub fn link_to(&self, other: &Self) -> Option<Link> {
        match (self, other) {
            (Self::Repo(repo), other) | (other, Self::Repo(repo)) => match other {
                Self::Project(project) => Some(Link::Project(ProjectLink::new(project, repo.id))),
                Self::Share(share) => Some(Link::Share(ShareLink {
                    share: share.clone(),
                    repo_id: repo.id,
                })),
                Self::Repo(_) => None,
            },
            _ => None,
        }
    }
}

/// ドラッグしているもの
#[derive(Clone)]
pub struct Dragged {
    pub item: Item,
    /// 図の箱をつかんだか（false なら、選ぶ欄の行をつかんだ）
    pub placed: bool,
}

/// マウスについてくる札
pub struct DragLabel {
    text: SharedString,
    /// つかんだ要素の左上から、マウスまで
    offset: Point<Pixels>,
}

impl DragLabel {
    pub fn new(item: &Item, offset: Point<Pixels>) -> Self {
        Self {
            text: item.label().into(),
            offset,
        }
    }
}

impl Render for DragLabel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let gap = gpui::px(12.);
        div().pl(self.offset.x + gap).pt(self.offset.y + gap).child(
            div()
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(rgb(COLOR_FOCUS))
                .bg(rgb(COLOR_INPUT))
                .text_color(rgb(COLOR_TEXT))
                .text_xs()
                .child(self.text.clone()),
        )
    }
}

/// 落とされたフォルダを何として扱うか
#[derive(Debug, PartialEq, Eq)]
enum Folder {
    /// リポジトリの作業場所
    Local(RepoRef, Location),
    /// 共有フォルダ
    Share(String),
}

/// 落とされたフォルダを調べる（UI スレッドでは呼ばない）。
/// Git の作業フォルダなら案件のリポジトリの作業場所、そうでなければ共有フォルダとして扱う。
/// `target` は、フォルダを落とした先のリポジトリ
fn examine(folder: &Path, repos: &[RepoRef], target: Option<&RepoRef>) -> Result<Folder, String> {
    if !folder.is_dir() {
        return Err(format!("{} はフォルダではありません", folder.display()));
    }
    if !folder.ancestors().any(|f| f.join(".git").exists()) {
        return Ok(Folder::Share(folder.to_string_lossy().into_owned()));
    }
    if let Some(repo) = target {
        let location = local_repos::inspect(repo, folder)?;
        return Ok(Folder::Local(repo.clone(), location));
    }
    let (location, remotes) = local_repos::identify(folder)?;
    let by_name = repos.iter().find(|repo| {
        remotes
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&repo.full_name))
    });
    // 名前で見つからなければ、GitHub で名前が変わったあとの古い URL かもしれないので 1 つずつ確かめる
    by_name
        .or_else(|| {
            repos
                .iter()
                .find(|repo| local_repos::inspect(repo, folder).is_ok())
        })
        .map(|repo| Folder::Local(repo.clone(), location.clone()))
        .ok_or_else(|| {
            format!(
                "{} は、この案件のどのリポジトリのクローンでもありません。先にリポジトリを案件に入れてください",
                location.label()
            )
        })
}

impl MainView {
    /// ドラッグを始めた
    pub fn drag_started(&mut self, item: &Item, cx: &mut Context<Self>) {
        self.screen.dragging = Some(item.clone());
        self.screen.connecting = None;
        self.screen.selected_link = None;
        cx.notify();
    }

    /// 案件に入れ（図の箱でなければ）、`target` とつなげるならつなぐ
    fn put(&mut self, dragged: &Dragged, target: Option<&Item>, cx: &mut Context<Self>) {
        let Some(id) = self.current_case().map(|c| c.id) else {
            return;
        };
        let link = target.and_then(|target| dragged.item.link_to(target));
        if dragged.placed && link.is_none() {
            return;
        }
        let dragged = dragged.clone();
        self.edit_cases(
            |cases| {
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
        );
    }

    /// 図の箱の上で放した
    pub fn dropped_on_item(&mut self, dragged: &Dragged, target: &Item, cx: &mut Context<Self>) {
        self.put(dragged, Some(target), cx);
    }

    /// 図の、箱のないところで放した
    pub fn dropped_on_map(&mut self, dragged: &Dragged, cx: &mut Context<Self>) {
        self.put(dragged, None, cx);
    }

    /// 案件のタブの上で放した。リポジトリだけを、その案件へ移す
    pub fn dropped_on_case(&mut self, dragged: &Dragged, id: u64, cx: &mut Context<Self>) {
        let Item::Repo(repo) = &dragged.item else {
            return;
        };
        if self
            .cases
            .case_of(repo.id)
            .is_some_and(|case| case.id == id)
        {
            return;
        }
        let repo = repo.clone();
        self.edit_cases(|cases| cases.add_repo(id, repo), cx);
    }

    /// 箱を押した。1 つ目ならつなぐ元にし、2 つ目ならつなぐ
    pub fn item_clicked(&mut self, item: &Item, cx: &mut Context<Self>) {
        self.screen.selected_link = None;
        match self.screen.connecting.take() {
            Some(first) if first == *item => {}
            Some(first) if first.link_to(item).is_some() => {
                let first = Dragged {
                    item: first,
                    placed: true,
                };
                self.put(&first, Some(item), cx);
            }
            _ => self.screen.connecting = Some(item.clone()),
        }
        cx.notify();
    }

    /// エクスプローラーなどからフォルダを落とした
    pub fn dropped_folders(
        &mut self,
        paths: &ExternalPaths,
        target: Option<RepoRef>,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_when_broken(cx) {
            return;
        }
        let Some((id, repos)) = self.current_case().map(|c| (c.id, c.repos.clone())) else {
            return;
        };
        let paths: Vec<PathBuf> = paths.paths().to_vec();
        self.screen.note = Some("落としたフォルダを確かめています…".into());
        cx.notify();
        let share_target = target.as_ref().map(|repo| repo.id);
        Self::run_in_background(
            cx,
            move || -> Vec<Result<Folder, String>> {
                paths
                    .iter()
                    .map(|path| examine(path, &repos, target.as_ref()))
                    .collect()
            },
            move |view, results, cx| {
                let mut errors = Vec::new();
                for result in results {
                    view.screen.note = None;
                    match result {
                        Ok(Folder::Local(repo, location)) => view.link_local(repo, location, cx),
                        Ok(Folder::Share(path)) => view.put_share(id, &path, share_target, cx),
                        Err(e) => errors.push(e),
                    }
                    errors.extend(view.screen.note.take());
                }
                view.check_shares(cx);
                view.screen.note = (!errors.is_empty()).then(|| errors.join("\n"));
            },
        );
    }

    /// 共有フォルダを案件に入れ、`repo_id` があればつなぐ
    pub fn put_share(&mut self, id: u64, path: &str, repo_id: Option<u64>, cx: &mut Context<Self>) {
        self.edit_cases(
            |cases| {
                if let (Some(share), Some(repo_id)) = (cases.add_share(id, path), repo_id) {
                    cases.link(id, Link::Share(ShareLink { share, repo_id }));
                }
            },
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(id: u64, name: &str) -> RepoRef {
        RepoRef {
            id,
            full_name: name.into(),
        }
    }

    #[test]
    fn links_only_with_a_repo() {
        let project = Item::Project(ProjectRef {
            space: "example.backlog.jp".into(),
            id: 7,
            key: "SHOP".into(),
            name: "販売".into(),
        });
        let share = Item::Share(r"C:\共有\営業".into());
        let app = Item::Repo(repo(1, "example/app"));
        assert!(matches!(project.link_to(&app), Some(Link::Project(l)) if l.repo_id == 1));
        // どちらからつないでも同じ線になる
        assert_eq!(app.link_to(&project), project.link_to(&app));
        assert!(matches!(app.link_to(&share), Some(Link::Share(_))));
        assert_eq!(project.link_to(&share), None);
        assert_eq!(app.link_to(&app), None);
        assert_eq!(share.label(), "営業");
    }

    #[test]
    fn tells_clones_from_shared_folders() {
        let dir = std::env::temp_dir().join(format!("project-bridge-drop-{}", std::process::id()));
        let (clone, share) = (dir.join("clone"), dir.join("share"));
        std::fs::create_dir_all(&clone).unwrap();
        std::fs::create_dir_all(&share).unwrap();
        let location = Location::from_path(&clone);
        location.git(&["init", "-q"]).unwrap();
        location
            .git(&[
                "remote",
                "add",
                "origin",
                "git@example-work:example/app.git",
            ])
            .unwrap();
        let repos = [repo(1, "example/web"), repo(2, "Example/App")];

        let found = examine(&clone, &repos, None);
        assert!(
            matches!(&found, Ok(Folder::Local(r, _)) if r.id == 2),
            "{found:?}"
        );
        // 落とした先のリポジトリと違うクローンや、案件にないリポジトリのクローンは断る
        assert!(examine(&clone, &repos, Some(&repos[0])).is_err());
        assert!(examine(&clone, &repos[..1], None).is_err());
        assert_eq!(
            examine(&share, &repos, Some(&repos[0])),
            Ok(Folder::Share(share.to_string_lossy().into_owned()))
        );
        assert!(examine(&dir.join("ない"), &repos, None).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
