//! ページとフォルダの箱の全体と、箱の開き方に応じた図。

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use ultra_tree_view::{NodeId, OnCycle, Tree};

use crate::knowledge::{Links, Place};

/// 一番上のフォルダごとの色
const COLORS: [u32; 7] = [
    0x5865f2, 0x00a8fc, 0x57f287, 0xf0b232, 0xeb459e, 0x9b84ee, 0x1abc9c,
];
const GRAY: u32 = 0x80848e;

/// 図の箱 1 つ
#[derive(Debug, Clone)]
pub struct Item {
    pub title: String,
    pub detail: String,
    pub color: u32,
    pub is_page: bool,
    pub selected: bool,
}

/// ページとフォルダの全体
pub struct KnowledgeMap {
    /// ページとフォルダの番号をすべて持つ。つながりは入れない
    all: Tree<Item>,
    /// `Links::pages` の順の番号
    pub pages: Vec<NodeId>,
    links: Vec<MapLink>,
    /// 隠している種類。ここにない種類でも書いてあるつながりは、隠さない
    hidden: HashSet<Place>,
    /// フォルダ（バンドルの中での場所）の番号
    folders: BTreeMap<String, NodeId>,
    /// ページやフォルダの、すぐ外側のフォルダ
    outer: HashMap<NodeId, NodeId>,
}

/// 2 つのページのつながり
struct MapLink {
    /// 書いたページ
    from: NodeId,
    /// 挙げたページ
    to: NodeId,
    places: BTreeSet<Place>,
}

/// 図に出すもの
pub struct Diagram {
    pub tree: Tree<Item>,
    /// 開いているフォルダの中身と、そのフォルダ
    pub frames: HashMap<NodeId, NodeId>,
    /// 束ねた線（左, 右）
    pub lines: HashMap<(NodeId, NodeId), Line>,
}

/// 束ねた線の、つながりの本数
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line {
    /// 左が右を挙げているもの
    pub forward: usize,
    /// 右が左を挙げているもの
    pub reverse: usize,
}

/// つながる相手と、書いてある場所
type Neighbor<'a> = (NodeId, &'a BTreeSet<Place>);

impl KnowledgeMap {
    pub fn new(links: &Links) -> Self {
        let mut all = Tree::new();
        let mut folders: BTreeMap<String, NodeId> = BTreeMap::new();
        let mut outer = HashMap::new();
        let mut sizes: BTreeMap<&str, usize> = BTreeMap::new();
        for page in &links.pages {
            for (at, _) in page.inner.match_indices('/') {
                *sizes.entry(&page.inner[..at]).or_default() += 1;
            }
        }
        // 短い順なので、外側のフォルダが先に来る
        let mut colors = COLORS.iter().cycle();
        for (path, count) in sizes {
            let parent = path.rsplit_once('/');
            let home = parent.and_then(|(parent, _)| folders.get(parent)).copied();
            let color = home
                .and_then(|id| all.get(id))
                .map(|item: &Item| item.color)
                .or_else(|| colors.next().copied())
                .unwrap_or(GRAY);
            let id = all.insert_root(Item {
                title: parent.map_or(path, |(_, name)| name).to_string(),
                detail: format!("{count} ページ"),
                color,
                is_page: false,
                selected: false,
            });
            outer.extend(home.map(|home| (id, home)));
            folders.insert(path.to_string(), id);
        }
        let mut pages = Vec::new();
        for page in &links.pages {
            let (folder, name) = page.inner.rsplit_once('/').unwrap_or(("", &page.inner));
            let home = folders.get(folder).copied();
            let color = home.and_then(|id| all.get(id)).map_or(GRAY, |i| i.color);
            let id = all.insert_root(Item {
                title: page.title.clone(),
                detail: format!("{} ・ {name}", page.kind),
                color,
                is_page: true,
                selected: false,
            });
            outer.extend(home.map(|home| (id, home)));
            pages.push(id);
        }
        let links = links.links.iter().map(|link| MapLink {
            from: pages[link.from],
            to: pages[link.to],
            places: link.places.clone(),
        });
        Self {
            links: links.collect(),
            hidden: HashSet::new(),
            all,
            pages,
            folders,
            outer,
        }
    }

    pub fn get(&self, id: NodeId) -> Option<&Item> {
        self.all.get(id)
    }

    pub fn folders(&self) -> &BTreeMap<String, NodeId> {
        &self.folders
    }

    /// `id` を囲むフォルダを、内側から
    pub fn around(&self, id: NodeId) -> impl Iterator<Item = NodeId> {
        std::iter::successors(self.outer.get(&id), |id| self.outer.get(id)).copied()
    }

    /// つながりの種類と本数。本文が先で、あとは多い順。1 つのつながりが、いくつもの種類に入ることがある
    pub fn places(&self) -> Vec<(&Place, usize)> {
        let mut counts: BTreeMap<&Place, usize> = BTreeMap::new();
        for place in self.links.iter().flat_map(|link| &link.places) {
            *counts.entry(place).or_default() += 1;
        }
        let mut places: Vec<_> = counts.into_iter().collect();
        places.sort_by_key(|(place, count)| (**place != Place::Body, Reverse(*count)));
        places
    }

    pub fn hidden(&self) -> &HashSet<Place> {
        &self.hidden
    }

    pub fn set_hidden(&mut self, hidden: HashSet<Place>) {
        self.hidden = hidden;
    }

    /// 隠していない種類でも書いてある、つながり
    fn visible(&self) -> impl Iterator<Item = &MapLink> {
        let shown = |link: &&MapLink| link.places.iter().any(|p| !self.hidden.contains(p));
        self.links.iter().filter(shown)
    }

    /// 出しているつながりの本数
    pub fn visible_count(&self) -> usize {
        self.visible().count()
    }

    /// `id` が挙げているページと、`id` を挙げているページ。それぞれ、書いてある場所を添える
    pub fn neighbors(&self, id: NodeId) -> (Vec<Neighbor<'_>>, Vec<Neighbor<'_>>) {
        let to = self.visible().filter(|link| link.from == id);
        let from = self.visible().filter(|link| link.to == id);
        (
            to.map(|link| (link.to, &link.places)).collect(),
            from.map(|link| (link.from, &link.places)).collect(),
        )
    }

    /// ページごとの、挙げている数と挙げられている数
    pub fn counts(&self) -> HashMap<NodeId, (usize, usize)> {
        let mut counts: HashMap<NodeId, (usize, usize)> = HashMap::new();
        for link in self.visible() {
            counts.entry(link.from).or_default().0 += 1;
            counts.entry(link.to).or_default().1 += 1;
        }
        counts
    }

    /// 閉じたフォルダと、`open` のフォルダの中身を出す。閉じたフォルダの中のつながりは、そのフォルダに束ねる
    pub fn diagram(&self, open: &HashSet<NodeId>, selected: Option<NodeId>) -> Diagram {
        // 閉じている、いちばん外側のフォルダ。なければ自分
        let shown = |id: NodeId| {
            let closed = self.around(id).filter(|outer| !open.contains(outer));
            closed.last().unwrap_or(id)
        };
        let mut bundles: BTreeMap<(NodeId, NodeId), usize> = BTreeMap::new();
        for link in self.visible() {
            let (from, to) = (shown(link.from), shown(link.to));
            if from != to {
                *bundles.entry((from, to)).or_default() += 1;
            }
        }
        let ids: Vec<NodeId> = self.all.ids().filter(|&id| shown(id) == id).collect();
        let frames = ids
            .iter()
            .filter_map(|id| Some((*id, *self.outer.get(id)?)))
            .collect();
        let mut tree = self.all.unlinked(ids);
        let lines = connect(&mut tree, &bundles);
        if let Some(item) = selected.and_then(|id| tree.get_mut(id)) {
            item.selected = true;
        }
        Diagram {
            tree,
            frames,
            lines,
        }
    }
}

/// 組ごとに 1 本の線でつなぎ、線ごとの本数を返す。
///
/// 互いに挙げ合うページは珍しくないので、循環を特別に見せない。左から右への本数が多くなる向きに置き、
/// 向きに合わないものは `reverse` に数える
fn connect(
    tree: &mut Tree<Item>,
    bundles: &BTreeMap<(NodeId, NodeId), usize>,
) -> HashMap<(NodeId, NodeId), Line> {
    let count = |from, to| bundles.get(&(from, to)).copied().unwrap_or(0);
    let pairs: BTreeSet<_> = bundles.keys().map(|&(a, b)| (a.min(b), a.max(b))).collect();
    let mut pairs: Vec<(NodeId, NodeId)> = pairs
        .into_iter()
        .map(|(a, b)| {
            if count(a, b) >= count(b, a) {
                (a, b)
            } else {
                (b, a)
            }
        })
        .collect();
    // 本数の多いものから向きを決める。ほかの箱を通って戻ってくるものは、逆向きにする
    pairs.sort_by_key(|&(a, b)| Reverse(count(a, b) + count(b, a)));
    let closing: HashSet<_> = tree
        .link_all(&pairs, OnCycle::Reverse)
        .expect("図にあるものだけをつなぐ")
        .into_iter()
        .collect();
    pairs
        .into_iter()
        .map(|(a, b)| {
            let (left, right) = if closing.contains(&(a, b)) {
                (b, a)
            } else {
                (a, b)
            };
            let line = Line {
                forward: count(left, right),
                reverse: count(right, left),
            };
            ((left, right), line)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::knowledge::{LinkedPage, PageLink};

    fn key(name: &str) -> Place {
        Place::Key(name.into())
    }

    fn link(from: usize, to: usize, places: &[Place]) -> PageLink {
        PageLink {
            from,
            to,
            places: places.iter().cloned().collect(),
        }
    }

    fn map() -> KnowledgeMap {
        let paths = ["top.md", "a/x.md", "a/deep/y.md", "b/z.md"];
        KnowledgeMap::new(&Links {
            pages: paths
                .map(|path| LinkedPage {
                    path: path.into(),
                    inner: path.into(),
                    title: path.into(),
                    kind: "Note".into(),
                })
                .into(),
            // x → z、y → z、z → x、top → x
            links: vec![
                link(1, 3, &[Place::Body, key("sources")]),
                link(2, 3, &[key("sources")]),
                link(3, 1, &[Place::Body]),
                link(0, 1, &[key("affects")]),
            ],
            ..Links::default()
        })
    }

    fn titles(diagram: &Diagram) -> Vec<&str> {
        let tree = &diagram.tree;
        tree.ids()
            .filter_map(|id| Some(tree.get(id)?.title.as_str()))
            .collect()
    }

    #[test]
    fn bundles_links_into_closed_folders() {
        let map = map();
        let diagram = map.diagram(&HashSet::new(), None);
        assert_eq!(titles(&diagram), ["a", "b", "top.md"]);
        assert!(diagram.frames.is_empty());
        let (a, b) = (map.folders()["a"], map.folders()["b"]);
        assert_eq!(
            diagram.lines[&(a, b)],
            Line {
                forward: 2,
                reverse: 1
            }
        );
        assert_eq!(map.get(a).unwrap().detail, "2 ページ");
    }

    #[test]
    fn shows_contents_of_open_folders() {
        let map = map();
        // 外側が閉じていれば、内側だけ開いても出ない
        let deep = map.folders()["a/deep"];
        let closed = map.diagram(&HashSet::from([deep]), None);
        assert_eq!(titles(&closed), ["a", "b", "top.md"]);

        let open: HashSet<NodeId> = map.folders().values().copied().collect();
        let diagram = map.diagram(&open, Some(map.pages[1]));
        assert_eq!(diagram.tree.len(), 7);
        assert_eq!(diagram.frames[&map.pages[2]], deep);
        assert!(diagram.tree.get(map.pages[1]).unwrap().selected);
        let total: usize = diagram.lines.values().map(|l| l.forward + l.reverse).sum();
        assert_eq!(total, 4);
        // 循環があっても、赤い点線にはしない
        assert!(diagram.tree.cycle_links().is_empty());
    }

    #[test]
    fn lists_neighbors_in_both_directions() {
        let map = map();
        let [top, x, _, z] = map.pages[..] else {
            panic!("ページは 4 つ")
        };
        let (to, from) = map.neighbors(x);
        let ids = |list: Vec<Neighbor>| list.iter().map(|(id, _)| *id).collect::<Vec<_>>();
        assert_eq!(
            to[0].1,
            &BTreeSet::from([Place::Body, key("sources")]),
            "書いてある場所を添える"
        );
        assert_eq!((ids(to), ids(from)), (vec![z], vec![z, top]));
        assert_eq!(map.counts()[&x], (1, 2));
    }

    #[test]
    fn hides_links_by_place() {
        let mut map = map();
        assert_eq!(
            map.places(),
            [
                (&Place::Body, 2),
                (&key("sources"), 2),
                (&key("affects"), 1)
            ]
        );
        // x → z は sources にも書いてあるので、本文を隠しても残る
        map.set_hidden(HashSet::from([Place::Body]));
        let [top, x, y, z] = map.pages[..] else {
            panic!("ページは 4 つ")
        };
        assert_eq!(map.visible_count(), 3);
        assert_eq!(map.counts()[&z], (0, 2));
        map.set_hidden(HashSet::from([Place::Body, key("affects")]));
        let open: HashSet<NodeId> = map.folders().values().copied().collect();
        let diagram = map.diagram(&open, None);
        let lines: HashSet<_> = diagram.lines.keys().copied().collect();
        assert_eq!(lines, HashSet::from([(x, z), (y, z)]));
        // つながりを隠しても、ページは出す
        assert!(diagram.tree.get(top).is_some());
        assert!(!map.counts().contains_key(&top));
        // 隠しても、種類の一覧と本数は変わらない
        assert_eq!(map.places().len(), 3);
    }
}
