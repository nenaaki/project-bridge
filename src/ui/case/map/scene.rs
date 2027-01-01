//! 案件の中身から、図の箱の並べ方と線を決める。

use std::collections::HashMap;
use std::time::Instant;

use gpui::Window;

use super::cards::{BADGE_ROW, LINK_ROW, box_height, issue_badges, report_badges, usage_badges};
use super::layout::{self, BOX_HEIGHT, Curve, Map, Motion, Position};
use crate::cases::{Case, Link, RepoRef};
use crate::knowledge::Sources;
use crate::local::Location;
use crate::state::{Fact, GithubState, LocalInfo, Workspace};

/// 箱の上端から、共有フォルダの線を出す高さ（作業場所の線と重ならないように下げる）
const SHARE_LINE_Y: f32 = BOX_HEIGHT - 14.;
/// 作業場所の箱の高さ（使えるかのバッジと、起動のボタンの行が、必ず 1 つずつ付く）
pub const FOLDER_HEIGHT: f32 = BOX_HEIGHT + BADGE_ROW + LINK_ROW;
/// 図の幅の下限（これより狭いウィンドウでは、右側が切れる）
const MIN_MAP_WIDTH: f32 = 620.;
/// 画面の端から図までの余白（左右の合計）
const MAP_MARGIN: f32 = 80.;

/// 図に出すもの一式
pub struct Scene<'a> {
    pub case: &'a Case,
    pub repos: Vec<RepoView>,
    pub issue_repos: Vec<&'a RepoRef>,
    /// 出す共有フォルダ（切り離し済みなら空）
    pub shares: &'a [String],
    pub share_heights: Vec<f32>,
    /// どのナレッジも、原本と切り離し済みか
    pub detached: bool,
    pub width: f32,
    /// タスク管理の箱の高さ（プロジェクト、Issue の順）
    pub task_heights: Vec<f32>,
    pub repo_heights: Vec<f32>,
    pub map: Map,
}

/// 図の線。利用者がつないだものだけが `link` を持ち、選んで外せる
#[derive(Clone)]
pub struct MapLine {
    pub curve: Curve,
    pub dashed: bool,
    pub link: Option<Link>,
}

/// 図に出すリポジトリ
pub struct RepoView {
    pub repo: RepoRef,
    pub locations: Vec<Location>,
    pub detail: String,
    /// ナレッジがあるときの、それを確かめた作業場所
    pub knowledge: Option<Location>,
    /// ナレッジがあるときの、原本との接続
    sources: Option<Sources>,
}

impl RepoView {
    fn new(repo: &RepoRef, workspace: &Workspace) -> Self {
        let locations: Vec<Location> = workspace.locations_of(repo.id).cloned().collect();
        let infos: Vec<Option<&LocalInfo>> =
            locations.iter().map(|l| workspace.local_info(l)).collect();
        // 作業場所のうち、最初にナレッジを確かめられたものを使う
        let known = locations
            .iter()
            .zip(&infos)
            .find_map(|(place, info)| Some((place, info.as_ref()?.knowledge.as_ref()?)));
        let knowledge = known
            .filter(|(_, knowledge)| matches!(knowledge, Ok(Some(_))))
            .map(|(place, _)| place.clone());
        let (detail, sources) = match known.map(|(_, knowledge)| knowledge) {
            Some(Ok(Some(summary))) => {
                let sources = match summary.sources {
                    Sources::Connected => "原本と接続中",
                    Sources::Detached => "原本と切り離し済み",
                    Sources::Unknown => "原本との接続は宣言なし",
                };
                (
                    format!("ナレッジ {} ページ ・ {sources}", summary.pages),
                    Some(summary.sources),
                )
            }
            Some(Ok(None)) => ("ナレッジなし".to_string(), None),
            Some(Err(e)) => (format!("ナレッジを確かめられません: {e}"), None),
            None if infos.iter().any(Option::is_none) => ("確認しています…".to_string(), None),
            None => ("ナレッジは未確認".to_string(), None),
        };
        Self {
            repo: repo.clone(),
            locations,
            detail,
            knowledge,
            sources,
        }
    }
}

impl<'a> Scene<'a> {
    pub fn new(
        case: &'a Case,
        workspace: &Workspace,
        github: &GithubState,
        share_height: impl Fn(&str) -> f32,
        window: &Window,
    ) -> Self {
        let repos: Vec<RepoView> = case
            .repos
            .iter()
            .map(|repo| RepoView::new(repo, workspace))
            .collect();
        // ナレッジのあるリポジトリがすべて切り離し済みなら、共有フォルダは要らない
        let known: Vec<Sources> = repos.iter().filter_map(|r| r.sources).collect();
        let detached = !known.is_empty() && known.iter().all(|s| *s == Sources::Detached);
        let shares: &[String] = if detached { &[] } else { &case.shares };
        let issue_repos = case.issue_repos();
        let (project_links, share_links) = connections(case, &issue_repos, shares);

        let width = (f32::from(window.viewport_size().width) - MAP_MARGIN).max(MIN_MAP_WIDTH);
        let column_width = layout::column_width(width);
        let issue_facts = |repo: &RepoRef| github.issues_of(repo.id).and_then(known_fact);
        let task_heights: Vec<f32> = case
            .projects
            .iter()
            .map(|p| usage_badges(&p.usage))
            .chain(issue_repos.iter().map(|r| issue_badges(issue_facts(r))))
            .map(|badges| box_height(&badges, column_width))
            .collect();
        let repo_heights: Vec<f32> = repos
            .iter()
            .map(|r| {
                let link = if r.knowledge.is_some() { LINK_ROW } else { 0. };
                box_height(&report_badges(case, r.repo.id), column_width) + link
            })
            .collect();
        let folders = repos.iter().map(|r| r.locations.len());
        let repo_sizes: Vec<(usize, f32)> = folders.zip(repo_heights.iter().copied()).collect();
        let share_heights: Vec<f32> = shares.iter().map(|s| share_height(s)).collect();
        let map = layout::layout(&layout::Input {
            width,
            projects: &task_heights,
            repos: &repo_sizes,
            folder_height: FOLDER_HEIGHT,
            shares: &share_heights,
            project_links: &project_links,
            share_links: &share_links,
        });
        Self {
            case,
            repos,
            issue_repos,
            shares,
            detached,
            width,
            task_heights,
            repo_heights,
            share_heights,
            map,
        }
    }

    /// 並べ直したときに箱が動いて見えるよう、いま描く位置に置き換える
    pub fn move_boxes(&mut self, motion: &mut Motion, window: &Window) {
        let (case, map) = (self.case, &mut self.map);
        let mut boxes: Vec<(String, &mut Position)> = Vec::new();
        // 何も入っていない列にも、「未設定」の箱が 1 つある
        let count = case.projects.len().min(map.projects.len());
        let (project_boxes, issue_boxes) = map.projects.split_at_mut(count);
        for (project, position) in case.projects.iter().zip(project_boxes) {
            boxes.push((
                format!("project {} {}", project.space, project.id),
                position,
            ));
        }
        for (repo, position) in self.issue_repos.iter().zip(issue_boxes) {
            boxes.push((format!("issues {}", repo.id), position));
        }
        for ((repo, position), folders) in
            self.repos.iter().zip(&mut map.repos).zip(&mut map.folders)
        {
            boxes.push((format!("repo {}", repo.repo.id), position));
            for (i, position) in folders.iter_mut().enumerate() {
                let place = repo.locations.get(i).map(Location::label);
                let id = format!("folder {} {}", repo.repo.id, place.unwrap_or_default());
                boxes.push((id, position));
            }
        }
        for (share, position) in self.shares.iter().zip(&mut map.shares) {
            boxes.push((format!("share {share}"), position));
        }
        let targets: HashMap<String, Position> =
            boxes.iter().map(|(id, p)| (id.clone(), **p)).collect();
        let scene = format!("{} {}", case.id, self.width);
        let (now, moving) = motion.update(scene, targets, Instant::now());
        for (id, position) in boxes {
            if let Some(shown) = now.get(&id) {
                *position = *shown;
            }
        }
        if moving {
            window.request_animation_frame();
        }
    }

    /// 図の線を、箱の位置から作る
    pub fn lines(&self) -> Vec<MapLine> {
        let (case, map) = (self.case, &self.map);
        let center = BOX_HEIGHT / 2.;
        let between = |left: Position, right: Position, left_y: f32| {
            Curve::between(left, right, map.column_width, (left_y, center))
        };
        let repo_at = |id: u64| {
            let index = case.repos.iter().position(|r| r.id == id)?;
            map.repos.get(index).copied()
        };
        let mut lines = Vec::new();
        // コード ↔ 作業場所（リモートの URL で決まるので、つなぎ替えられない）
        for ((repo, position), folders) in self.repos.iter().zip(&map.repos).zip(&map.folders) {
            for folder in folders.iter().take(repo.locations.len()) {
                lines.push(MapLine {
                    curve: between(*position, *folder, center),
                    dashed: false,
                    link: None,
                });
            }
        }
        // Issue ↔ コード（同じリポジトリのものなので、つなぎ替えられない）
        let issue_boxes = map.projects.iter().skip(case.projects.len());
        for (repo, position) in self.issue_repos.iter().zip(issue_boxes) {
            if let Some(target) = repo_at(repo.id) {
                lines.push(MapLine {
                    curve: between(*position, target, center),
                    dashed: false,
                    link: None,
                });
            }
        }
        for link in &case.project_links {
            let project = case.projects.iter().position(|p| link.is_of(p));
            if let (Some(project), Some(repo)) = (project, repo_at(link.repo_id)) {
                lines.push(MapLine {
                    curve: between(map.projects[project], repo, center),
                    dashed: false,
                    link: Some(Link::Project(link.clone())),
                });
            }
        }
        for link in &case.share_links {
            let share = self.shares.iter().position(|s| *s == link.share);
            if let (Some(share), Some(repo)) = (share, repo_at(link.repo_id)) {
                lines.push(MapLine {
                    curve: between(repo, map.shares[share], SHARE_LINE_Y),
                    dashed: true,
                    link: Some(Link::Share(link.clone())),
                });
            }
        }
        lines
    }
}

/// 読めた事実（確認中か、読めなければ None）
fn known_fact<T>(fact: &Fact<T>) -> Option<&T> {
    fact.as_ref()?.as_ref().ok()
}

/// 線でつながる箱の番号の組（タスク管理とリポジトリ、共有フォルダとリポジトリ）
type Connections = (Vec<(usize, usize)>, Vec<(usize, usize)>);

fn connections(case: &Case, issue_repos: &[&RepoRef], shares: &[String]) -> Connections {
    let repo_index = |id: u64| case.repos.iter().position(|r| r.id == id);
    let project_links: Vec<(usize, usize)> = case
        .project_links
        .iter()
        .filter_map(|link| {
            let project = case.projects.iter().position(|p| link.is_of(p))?;
            Some((project, repo_index(link.repo_id)?))
        })
        // Issue の箱は、プロジェクトの箱の後ろに並べ、そのリポジトリにつなぐ
        .chain(
            issue_repos
                .iter()
                .enumerate()
                .filter_map(|(i, repo)| Some((case.projects.len() + i, repo_index(repo.id)?))),
        )
        .collect();
    let share_links: Vec<(usize, usize)> = case
        .share_links
        .iter()
        .filter_map(|link| {
            let share = shares.iter().position(|s| *s == link.share)?;
            Some((share, repo_index(link.repo_id)?))
        })
        .collect();
    (project_links, share_links)
}
