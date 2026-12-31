//! 案件の図でつかめるものと、つなげる組。
//!
//! GPUI は、受け取れない相手に落としても（`can_drop` が false でも）ドラッグを終わらせ、
//! 外側の要素にも渡さない。そのため、どの箱も受け取り、何をするかは受け取った側（`map`）で決める。

use std::path::Path;

use gpui::{
    App, Context, Div, Pixels, Point, SharedString, Stateful, Window, div, prelude::*, px, rgb,
};

use crate::cases::{Link, ProjectLink, ProjectRef, RepoRef, ShareLink};
use crate::ui::theme;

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
        let gap = px(12.);
        div().pl(self.offset.x + gap).pt(self.offset.y + gap).child(
            div()
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(rgb(theme::FOCUS))
                .bg(rgb(theme::INPUT))
                .text_color(rgb(theme::TEXT))
                .text_xs()
                .child(self.text.clone()),
        )
    }
}

/// ドラッグできるようにする。`on_start` には、つかんだ要素の左上からマウスまでの距離を渡す
pub fn draggable(
    element: Stateful<Div>,
    item: Item,
    placed: bool,
    on_start: impl Fn(&Item, Point<Pixels>, &Window, &mut App) + 'static,
) -> Stateful<Div> {
    element.on_drag(
        Dragged { item, placed },
        move |dragged, offset, window, cx| {
            on_start(&dragged.item, offset, window, cx);
            cx.new(|_| DragLabel::new(&dragged.item, offset))
        },
    )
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
            usage: Default::default(),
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
}
