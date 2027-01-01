//! 案件のつながりの図の、箱の並べ方と線の形を計算する（描くのは `mod.rs` と `lines.rs`）。
//!
//! 左から Backlog・GitHub・この PC の 3 列。箱の位置は利用者に決めさせず、
//! 線の交差が減り、つながった箱どうしが近くなるように並べる。

use std::collections::HashMap;
use std::time::{Duration, Instant};

pub const BOX_HEIGHT: f32 = 80.;
/// 上下の箱の間
const BOX_GAP: f32 = 12.;
pub const COLUMN_GAP: f32 = 60.;
/// 作業場所と共有フォルダの間に足す隙間
const SHARE_GAP: f32 = 8.;
/// 並べ替えを繰り返す回数（数個から数十個の箱なら、これで落ち着く）
const ROUNDS: usize = 6;
/// 箱が新しい位置へ動く時間
const MOVE_TIME: Duration = Duration::from_millis(220);

/// 図に出すもの。線は、それぞれの並びの中の番号の組
pub struct Input<'a> {
    pub width: f32,
    /// プロジェクトごとの箱の高さ（付けたバッジの数で変わる）
    pub projects: &'a [f32],
    /// リポジトリごとの、この PC の作業場所の数と、箱の高さ
    pub repos: &'a [(usize, f32)],
    /// 作業場所の箱の高さ（未設定と出す箱は `BOX_HEIGHT`）
    pub folder_height: f32,
    /// 共有フォルダごとの箱の高さ
    pub shares: &'a [f32],
    /// （プロジェクト, リポジトリ）
    pub project_links: &'a [(usize, usize)],
    /// （共有フォルダ, リポジトリ）
    pub share_links: &'a [(usize, usize)],
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Position {
    pub x: f32,
    pub y: f32,
}

/// 箱の位置（渡した並びの順）。何もない列にも、「未設定」と出すための箱を 1 つ置く
#[derive(Debug, Default)]
pub struct Map {
    pub column_width: f32,
    pub height: f32,
    pub projects: Vec<Position>,
    pub repos: Vec<Position>,
    /// リポジトリごとの作業場所
    pub folders: Vec<Vec<Position>>,
    pub shares: Vec<Position>,
}

pub fn layout(input: &Input) -> Map {
    let column_width = column_width(input.width);
    let column = |index: usize| index as f32 * (column_width + COLUMN_GAP);
    let repo_count = input.repos.len();
    let (project_order, repo_order) =
        arrange(input.projects.len(), repo_count, input.project_links);

    let mut repos = vec![Position::default(); repo_count];
    let mut folders = vec![Vec::new(); repo_count];
    let mut y = 0.;
    for &repo in &repo_order {
        repos[repo] = Position { x: column(1), y };
        let (count, height) = input.repos[repo];
        let next = y + height + BOX_GAP;
        let folder_height = if count == 0 {
            BOX_HEIGHT
        } else {
            input.folder_height
        };
        for _ in 0..count.max(1) {
            folders[repo].push(Position { x: column(2), y });
            y += folder_height + BOX_GAP;
        }
        y = y.max(next);
    }
    let share_top = if repo_count > 0 { y + SHARE_GAP } else { 0. };
    if repos.is_empty() {
        repos.push(Position {
            x: column(1),
            y: 0.,
        });
    }

    // プロジェクトは、つないだリポジトリの高さの平均に置き、重なるときは下へずらす
    let mut projects = vec![Position::default(); input.projects.len().max(1)];
    let mut free = 0_f32;
    for &project in &project_order {
        let linked = partners(input.project_links, project, |(p, r)| (p, repos[r].y));
        let y = mean(&linked).map_or(free, |mean| mean.max(free));
        projects[project] = Position { x: column(0), y };
        free = y + input.projects[project] + BOX_GAP;
    }

    // 共有フォルダは作業場所の下に、つないだリポジトリの順で並べる
    let mut share_order: Vec<usize> = (0..input.shares.len()).collect();
    sort_by_partners(&mut share_order, |share| {
        partners(input.share_links, share, |(s, r)| (s, repos[r].y))
    });
    let mut shares = vec![Position::default(); input.shares.len().max(1)];
    let placeholder = [0];
    let share_order: &[usize] = if share_order.is_empty() {
        &placeholder
    } else {
        &share_order
    };
    let share_height = |share: usize| input.shares.get(share).unwrap_or(&BOX_HEIGHT);
    let mut share_y = share_top;
    for &share in share_order {
        shares[share] = Position {
            x: column(2),
            y: share_y,
        };
        share_y += share_height(share) + BOX_GAP;
    }

    let height = projects
        .iter()
        .enumerate()
        .map(|(i, b)| b.y + input.projects.get(i).unwrap_or(&BOX_HEIGHT))
        .chain([share_y - BOX_GAP])
        .chain([y - BOX_GAP])
        .fold(0., f32::max);
    Map {
        column_width,
        height,
        projects,
        repos,
        folders,
        shares,
    }
}

/// 図の列の幅
pub fn column_width(width: f32) -> f32 {
    ((width - COLUMN_GAP * 2.) / 3.).floor()
}

/// 幅 `widths` のものを左から並べ、`limit` を超えたら折り返すときの行の数
pub fn wrapped_rows(widths: &[f32], gap: f32, limit: f32) -> usize {
    let mut rows = 0;
    let mut used = f32::INFINITY;
    for width in widths {
        if used + gap + width > limit {
            rows += 1;
            used = *width;
        } else {
            used += gap + width;
        }
    }
    rows
}

/// `own` につながる相手の値を集める。`pick` は線を（自分, 相手の値）にする
fn partners(
    links: &[(usize, usize)],
    own: usize,
    pick: impl Fn((usize, usize)) -> (usize, f32),
) -> Vec<f32> {
    links
        .iter()
        .map(|link| pick(*link))
        .filter(|(index, _)| *index == own)
        .map(|(_, value)| value)
        .collect()
}

fn mean(values: &[f32]) -> Option<f32> {
    (!values.is_empty()).then(|| values.iter().sum::<f32>() / values.len() as f32)
}

/// つながる相手の位置の平均の順に並べる。つながりのないものは後ろへ（同じなら元の順）
fn sort_by_partners(order: &mut [usize], partners: impl Fn(usize) -> Vec<f32>) {
    order.sort_by(|a, b| {
        let key = |index: &usize| mean(&partners(*index)).unwrap_or(f32::INFINITY);
        key(a).total_cmp(&key(b))
    });
}

/// 並び順の中での位置（番号から引く）
fn ranks(order: &[usize]) -> Vec<f32> {
    let mut ranks = vec![0.; order.len()];
    for (rank, &index) in order.iter().enumerate() {
        ranks[index] = rank as f32;
    }
    ranks
}

/// プロジェクトとリポジトリの並び順。線の交差がいちばん少なく、次に線がいちばん短いものを選ぶ。
/// 同じなら、入れた順に近いほうを残す
fn arrange(projects: usize, repos: usize, links: &[(usize, usize)]) -> (Vec<usize>, Vec<usize>) {
    let mut current: (Vec<usize>, Vec<usize>) = ((0..projects).collect(), (0..repos).collect());
    let mut best = current.clone();
    let mut best_cost = cost(&current, links);
    for _ in 0..ROUNDS {
        let rank = ranks(&current.0);
        sort_by_partners(&mut current.1, |repo| {
            partners(links, repo, |(p, r)| (r, rank[p]))
        });
        let rank = ranks(&current.1);
        sort_by_partners(&mut current.0, |project| {
            partners(links, project, |(p, r)| (p, rank[r]))
        });
        let cost = cost(&current, links);
        if cost < best_cost {
            best = current.clone();
            best_cost = cost;
        }
    }
    best
}

/// （線の交差の数, 線の長さの合計）
fn cost(order: &(Vec<usize>, Vec<usize>), links: &[(usize, usize)]) -> (usize, f32) {
    let (left, right) = (ranks(&order.0), ranks(&order.1));
    let ends: Vec<(f32, f32)> = links.iter().map(|&(p, r)| (left[p], right[r])).collect();
    let crossings = ends
        .iter()
        .enumerate()
        .flat_map(|(i, a)| ends[i + 1..].iter().map(move |b| (a, b)))
        .filter(|(a, b)| (a.0 - b.0) * (a.1 - b.1) < 0.)
        .count();
    (crossings, ends.iter().map(|(l, r)| (l - r).abs()).sum())
}

/// 箱と箱をつなぐ曲線（両端から水平に出る）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Curve {
    pub start: Position,
    pub end: Position,
}

impl Curve {
    /// 左の箱の右端から、右の箱の左端へ。`offset` は、それぞれの箱の上端から線を出す高さ
    pub fn between(left: Position, right: Position, width: f32, offset: (f32, f32)) -> Self {
        Self {
            start: Position {
                x: left.x + width,
                y: left.y + offset.0,
            },
            end: Position {
                x: right.x,
                y: right.y + offset.1,
            },
        }
    }

    /// 曲がり具合を決める 2 つの点
    pub fn controls(&self) -> (Position, Position) {
        let x = (self.start.x + self.end.x) / 2.;
        let at = |y: f32| Position { x, y };
        (at(self.start.y), at(self.end.y))
    }

    pub fn middle(&self) -> Position {
        self.at(0.5)
    }

    fn at(&self, t: f32) -> Position {
        let (a, b) = self.controls();
        let s = 1. - t;
        let mix = |p0: f32, p1: f32, p2: f32, p3: f32| {
            s * s * s * p0 + 3. * s * s * t * p1 + 3. * s * t * t * p2 + t * t * t * p3
        };
        Position {
            x: mix(self.start.x, a.x, b.x, self.end.x),
            y: mix(self.start.y, a.y, b.y, self.end.y),
        }
    }

    /// 点から曲線までのおおよその距離
    pub fn distance(&self, point: Position) -> f32 {
        const PARTS: usize = 24;
        let points: Vec<Position> = (0..=PARTS)
            .map(|i| self.at(i as f32 / PARTS as f32))
            .collect();
        points
            .windows(2)
            .map(|pair| distance_to_segment(point, pair[0], pair[1]))
            .fold(f32::INFINITY, f32::min)
    }
}

fn distance_to_segment(point: Position, a: Position, b: Position) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let length = dx * dx + dy * dy;
    let t = if length > 0. {
        (((point.x - a.x) * dx + (point.y - a.y) * dy) / length).clamp(0., 1.)
    } else {
        0.
    };
    (point.x - a.x - t * dx).hypot(point.y - a.y - t * dy)
}

/// 並べ直したときに、箱を前の位置から新しい位置へ動かす
#[derive(Default)]
pub struct Motion {
    /// 何の図か（案件やウィンドウの幅が変わったら、動かさずに置き直す）
    scene: String,
    from: HashMap<String, Position>,
    to: HashMap<String, Position>,
    started: Option<Instant>,
}

impl Motion {
    /// いま箱を描く位置と、まだ動いているか
    pub fn update(
        &mut self,
        scene: String,
        to: HashMap<String, Position>,
        now: Instant,
    ) -> (HashMap<String, Position>, bool) {
        if scene != self.scene {
            *self = Self {
                scene,
                to,
                ..Self::default()
            };
        } else if to != self.to {
            self.from = self.current(now);
            self.to = to;
            self.started = Some(now);
        }
        let moving = self.progress(now) < 1.;
        (self.current(now), moving)
    }

    fn progress(&self, now: Instant) -> f32 {
        self.started.map_or(1., |started| {
            let passed = now.saturating_duration_since(started);
            (passed.as_secs_f32() / MOVE_TIME.as_secs_f32()).min(1.)
        })
    }

    fn current(&self, now: Instant) -> HashMap<String, Position> {
        // はじめは速く、着く前にゆっくり
        let t = 1. - (1. - self.progress(now)).powi(3);
        self.to
            .iter()
            .map(|(id, to)| {
                let from = self.from.get(id).unwrap_or(to);
                let position = Position {
                    x: from.x + (to.x - from.x) * t,
                    y: from.y + (to.y - from.y) * t,
                };
                (id.clone(), position)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROW: f32 = BOX_HEIGHT + BOX_GAP;

    fn map(
        projects: usize,
        repos: &[usize],
        shares: usize,
        project_links: &[(usize, usize)],
        share_links: &[(usize, usize)],
    ) -> Map {
        let repos: Vec<(usize, f32)> = repos.iter().map(|n| (*n, BOX_HEIGHT)).collect();
        layout(&Input {
            width: 900.,
            repos: &repos,
            folder_height: BOX_HEIGHT,
            projects: &vec![BOX_HEIGHT; projects],
            shares: &vec![BOX_HEIGHT; shares],
            project_links,
            share_links,
        })
    }

    #[test]
    fn places_folders_beside_their_repo_and_shares_below() {
        let map = map(1, &[2, 0], 1, &[(0, 0)], &[]);
        assert_eq!(map.column_width, 260.);
        assert_eq!(map.folders[0].len(), 2);
        assert_eq!(map.repos[1].y, ROW * 2.);
        // 作業場所がなくても、「未設定」の箱を置く
        assert_eq!(map.folders[1][0].y, map.repos[1].y);
        assert_eq!(map.shares[0].y, ROW * 3. + SHARE_GAP);
        assert_eq!(map.height, map.shares[0].y + BOX_HEIGHT);
    }

    #[test]
    fn tall_shares_push_the_next_down() {
        let map = layout(&Input {
            width: 900.,
            projects: &[],
            repos: &[],
            folder_height: BOX_HEIGHT,
            shares: &[150., BOX_HEIGHT],
            project_links: &[],
            share_links: &[],
        });
        assert_eq!(map.shares[1].y, 150. + BOX_GAP);
        assert_eq!(map.height, 150. + BOX_GAP + BOX_HEIGHT);
    }

    #[test]
    fn tall_projects_push_the_next_down() {
        let map = layout(&Input {
            width: 900.,
            projects: &[150., BOX_HEIGHT],
            repos: &[],
            folder_height: BOX_HEIGHT,
            shares: &[],
            project_links: &[],
            share_links: &[],
        });
        assert_eq!(map.projects[1].y, 150. + BOX_GAP);
        assert_eq!(map.height, 150. + BOX_GAP + BOX_HEIGHT);
    }

    #[test]
    fn empty_case_has_placeholders() {
        let map = map(0, &[], 0, &[], &[]);
        assert_eq!(
            (map.projects.len(), map.repos.len(), map.shares.len()),
            (1, 1, 1)
        );
        assert_eq!(map.shares[0].y, 0.);
        assert!(map.folders.is_empty());
    }

    #[test]
    fn tall_repos_push_the_next_down() {
        let map = layout(&Input {
            width: 900.,
            projects: &[],
            repos: &[(1, 150.), (2, 150.), (0, BOX_HEIGHT)],
            folder_height: 100.,
            shares: &[],
            project_links: &[],
            share_links: &[],
        });
        let first = 150. + BOX_GAP;
        assert_eq!(map.repos[1].y, first);
        // 作業場所のほうが場所を取るときは、そちらに合わせる
        assert_eq!(map.repos[2].y, first + (100. + BOX_GAP) * 2.);
    }

    #[test]
    fn counts_wrapped_rows() {
        assert_eq!(wrapped_rows(&[], 4., 100.), 0);
        assert_eq!(wrapped_rows(&[48., 48.], 4., 100.), 1);
        assert_eq!(wrapped_rows(&[48., 49., 30.], 4., 100.), 2);
        // 1 つで幅を超えるものも 1 行に数える
        assert_eq!(wrapped_rows(&[200., 10.], 4., 100.), 2);
    }

    #[test]
    fn untangles_crossed_links() {
        let links = [(0, 2), (1, 0)];
        let (projects, repos) = arrange(2, 3, &links);
        assert_eq!(cost(&(projects, repos), &links), (0, 0.));
        // つながったものが同じ高さに並び、つながりのないリポジトリは下へ回る
        let map = map(2, &[1, 1, 1], 0, &links, &[]);
        assert_eq!(map.projects[0].y, map.repos[2].y);
        assert_eq!(map.projects[1].y, map.repos[0].y);
        assert_eq!(map.repos[1].y, ROW * 2.);
    }

    #[test]
    fn keeps_order_when_nothing_improves_and_never_overlaps() {
        assert_eq!(arrange(2, 3, &[]), (vec![0, 1], vec![0, 1, 2]));
        // すべて同じリポジトリにつないでも、箱は重ならない
        let map = map(3, &[1, 1], 2, &[(0, 1), (1, 1), (2, 1)], &[(1, 0), (0, 1)]);
        let mut ys: Vec<f32> = map.projects.iter().map(|p| p.y).collect();
        ys.sort_by(f32::total_cmp);
        assert!(ys.windows(2).all(|pair| pair[1] - pair[0] >= ROW));
        // 共有フォルダは、つないだリポジトリの上下の順
        assert_eq!(
            map.shares[0].y < map.shares[1].y,
            map.repos[1].y < map.repos[0].y
        );
    }

    #[test]
    fn finds_points_near_a_curve() {
        let at = |x, y| Position { x, y };
        let curve = Curve::between(at(0., 0.), at(160., 200.), 100., (40., 40.));
        assert_eq!((curve.start, curve.end), (at(100., 40.), at(160., 240.)));
        assert_eq!(curve.middle(), at(130., 140.));
        assert!(curve.distance(at(133., 140.)) < 4.);
        assert!(curve.distance(at(150., 60.)) > 15.);
    }

    #[test]
    fn moves_boxes_smoothly_only_within_the_same_scene() {
        let at = |y: f32| HashMap::from([("a".to_string(), Position { x: 0., y })]);
        let start = Instant::now();
        let mut motion = Motion::default();
        assert_eq!(motion.update("1".into(), at(0.), start), (at(0.), false));
        assert_eq!(motion.update("1".into(), at(100.), start), (at(0.), true));
        let (middle, moving) = motion.update("1".into(), at(100.), start + MOVE_TIME / 2);
        assert!(moving && middle["a"].y > 50. && middle["a"].y < 100.);
        let end = start + MOVE_TIME;
        assert_eq!(motion.update("1".into(), at(100.), end), (at(100.), false));
        assert_eq!(motion.update("2".into(), at(0.), end), (at(0.), false));
    }
}
