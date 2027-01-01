//! ナレッジのページの間のつながりを読む。
//!
//! 項目の意味（前提・影響先など）は案件ごとに違うので解釈せず、どこに書いてあっても
//! 「書いたページ → 挙げたページ」とし、書いてあった項目の名前だけを添える。つながりの良し悪しも判断しない。

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::{find_bundles, parse_pages, place_in, scalar};
use crate::local::Location;

/// 文字を書くための項目。`.md` で終わっていても、ページを挙げたことにしない
const TEXT_KEYS: [&str; 2] = ["title", "description"];

/// ナレッジのページ
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedPage {
    /// リポジトリの一番上からの場所（`/` 区切り）
    pub path: String,
    /// バンドルの中での場所
    pub inner: String,
    pub title: String,
    pub kind: String,
}

/// 2 つのページのつながり。ページは `Links::pages` の番号
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageLink {
    /// 書いたページ
    pub from: usize,
    /// 挙げたページ
    pub to: usize,
    /// 書いてあった場所（1 つ以上）
    pub places: BTreeSet<Place>,
}

/// つながりの書いてあった場所
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Place {
    Body,
    /// frontmatter の一番上の項目の名前
    Key(String),
}

/// いちばんページの多いバンドルの、ページとつながり
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Links {
    /// バンドルのフォルダ（リポジトリの一番上なら空）
    pub root: String,
    /// 場所の順
    pub pages: Vec<LinkedPage>,
    /// 書いたページと挙げたページの組ごとに 1 つ
    pub links: Vec<PageLink>,
    /// 挙げた先が Git で管理している `.md` に見つからなかったもの（書いたファイル, 挙げた先）
    pub missing: Vec<(String, String)>,
}

/// ページとつながりを読む（UI スレッドでは呼ばない）。バンドルがなければ None
pub fn read_links(location: &Location) -> Result<Option<Links>, String> {
    let files = location.git(&["ls-files", "-z", "--", "*.md"])?;
    let lines = location.git_grep(&[
        "-nIE",
        "-e",
        "^---[[:space:]]*$",
        // frontmatter の項目
        "-e",
        "^[A-Za-z_][A-Za-z0-9_-]*:",
        "-e",
        "^# ",
        // リンクと、リンクを読まないコードの範囲
        "-e",
        "\\.md",
        "-e",
        "^[[:space:]]*(```|~~~)",
        "--",
        "*.md",
    ])?;
    Ok(parse(&files, &lines))
}

/// 1 つのファイルから読んだもの
#[derive(Default)]
struct File {
    title: Option<String>,
    heading: Option<String>,
    kind: Option<String>,
    targets: Vec<(Place, String)>,
}

fn parse(files: &str, lines: &str) -> Option<Links> {
    let pages = parse_pages(lines);
    let bundles = find_bundles(&pages);
    // 同じ数なら後のものにする `max_by_key` の決まりも含めて、要約（`summarize`）と同じものを選ぶ
    let (main, bundle) = bundles
        .iter()
        .enumerate()
        .max_by_key(|(_, bundle)| bundle.pages.values().sum::<usize>())?;
    let roots: Vec<String> = bundles.iter().map(|bundle| bundle.root.clone()).collect();

    let mut read = read_files(lines);
    let mut result = Links {
        root: bundle.root.clone(),
        ..Links::default()
    };
    let mut sources = Vec::new();
    for page in pages.iter().filter(|page| page.has_type) {
        let Some((owner, inner)) = place_in(&roots, &page.path) else {
            continue;
        };
        if owner != main {
            continue;
        }
        let file = read.remove(page.path.as_str()).unwrap_or_default();
        let name = inner.rsplit('/').next().unwrap_or(inner);
        result.pages.push(LinkedPage {
            path: page.path.clone(),
            inner: inner.to_string(),
            title: file
                .title
                .or(file.heading)
                .unwrap_or_else(|| name.trim_end_matches(".md").to_string()),
            kind: file.kind.unwrap_or_default(),
        });
        sources.push(file.targets);
    }

    let index: HashMap<&str, usize> = result
        .pages
        .iter()
        .enumerate()
        .map(|(i, page)| (page.path.as_str(), i))
        .collect();
    let known: HashSet<&str> = files.split('\0').filter(|path| !path.is_empty()).collect();
    // 組ごとの、`result.links` での番号
    let mut seen: HashMap<(usize, usize), usize> = HashMap::new();
    for (own, targets) in sources.iter().enumerate() {
        let path = &result.pages[own].path;
        let mut lost = HashSet::new();
        for (place, target) in targets {
            let places = resolve(&bundle.root, path, target);
            if let Some(other) = places.iter().find_map(|place| index.get(place.as_str())) {
                if *other == own {
                    continue;
                }
                let at = *seen.entry((own, *other)).or_insert_with(|| {
                    result.links.push(PageLink {
                        from: own,
                        to: *other,
                        places: BTreeSet::new(),
                    });
                    result.links.len() - 1
                });
                result.links[at].places.insert(place.clone());
            } else if !places.iter().any(|place| known.contains(place.as_str()))
                && lost.insert(target)
            {
                result.missing.push((path.clone(), target.clone()));
            }
        }
    }
    Some(result)
}

/// `git grep -n` の出力（`パス:行番号:内容`）を、ファイルごとに読む
fn read_files(lines: &str) -> BTreeMap<&str, File> {
    let mut files: BTreeMap<&str, File> = BTreeMap::new();
    let mut current = "";
    let mut header = false;
    // いま読んでいる frontmatter の項目
    let mut key = "";
    let mut fence = None;
    for line in lines.lines() {
        let Some(end) = line.find(".md:").map(|at| at + ".md".len()) else {
            continue;
        };
        let (path, rest) = (&line[..end], &line[end + 1..]);
        let Some((number, text)) = rest.split_once(':') else {
            continue;
        };
        let file = files.entry(path).or_default();
        if path != current {
            current = path;
            (header, key, fence) = (number == "1" && text.starts_with("---"), "", None);
            if header {
                continue;
            }
        }
        if header {
            if text.starts_with("---") {
                header = false;
                continue;
            }
            let mut value = text;
            if !text.starts_with([' ', '-', '\t'])
                && let Some((name, rest)) = text.split_once(':')
            {
                (key, value) = (name, rest);
                match name {
                    "title" => file.title = scalar(rest),
                    "type" => file.kind = scalar(rest),
                    _ => {}
                }
            }
            if !TEXT_KEYS.contains(&key) {
                let targets = header_targets(value).into_iter();
                file.targets
                    .extend(targets.map(|target| (Place::Key(key.to_string()), target)));
            }
            continue;
        }
        let start = text.trim_start();
        let mark = ["```", "~~~"].into_iter().find(|m| start.starts_with(m));
        if mark.is_some() && (fence.is_none() || fence == mark) {
            fence = if fence.is_none() { mark } else { None };
        } else if fence.is_none() {
            if let Some(title) = text.strip_prefix("# ")
                && file.heading.is_none()
            {
                file.heading = Some(title.trim().to_string());
            }
            let targets = body_targets(text).into_iter();
            file.targets
                .extend(targets.map(|target| (Place::Body, target)));
        }
    }
    files
}

/// frontmatter の 1 行（`- /a.md`、`resource: /a.md`、`[/a.md, /b.md]`）で挙げたページ
fn header_targets(text: &str) -> Vec<String> {
    let text = text.trim().trim_start_matches("- ");
    let text = match text.split_once(": ") {
        Some((name, _)) if TEXT_KEYS.contains(&name.trim()) => return Vec::new(),
        Some((_, value)) => value,
        None => text,
    };
    text.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .split(',')
        .filter_map(scalar)
        .filter_map(|target| page_target(&target))
        .collect()
}

/// 本文の 1 行にあるリンク（`[文字](先)`）の先のページ
fn body_targets(line: &str) -> Vec<String> {
    without_code(line)
        .split("](")
        .skip(1)
        .filter_map(|rest| match rest.strip_prefix('<') {
            Some(rest) => rest.split_once('>'),
            None => rest.split_once(')'),
        })
        // 先の後ろに、題（`"..."`）が付くことがある
        .map(|(target, _)| target.split(" \"").next().unwrap_or(target))
        .filter_map(page_target)
        .collect()
}

/// リポジトリの中のページを指していれば、見出しの部分を除いて返す
fn page_target(target: &str) -> Option<String> {
    let target = target.split('#').next()?.trim();
    // `https:` や `share:` は、リポジトリの外を指す
    (target.ends_with(".md") && !target.contains(':')).then(|| decode(target))
}

/// 挙げた先の候補。`/` で始まるものは、OKF ではバンドルの一番上から、GitHub ではリポジトリの一番上から数える
fn resolve(root: &str, own: &str, target: &str) -> Vec<String> {
    if let Some(inner) = target.strip_prefix('/') {
        return [root, ""]
            .into_iter()
            .filter_map(|base| join(base, inner))
            .collect();
    }
    let folder = own.rsplit_once('/').map_or("", |(folder, _)| folder);
    join(folder, target).into_iter().collect()
}

/// `..` をたどって、つなぐ。リポジトリの外に出るなら None
fn join(folder: &str, target: &str) -> Option<String> {
    let mut parts: Vec<&str> = folder.split('/').filter(|part| !part.is_empty()).collect();
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// 1 行から、`` `コード` `` を取り除く
fn without_code(line: &str) -> String {
    let mut result = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(start) = rest.find('`') {
        let length = rest[start..].bytes().take_while(|b| *b == b'`').count();
        let (mark, after) = rest[start..].split_at(length);
        result.push_str(&rest[..start]);
        match after.find(mark) {
            Some(end) => rest = &after[end + length..],
            None => {
                result.push_str(mark);
                rest = after;
            }
        }
    }
    result + rest
}

/// `%20` などを元の文字に戻す
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut result = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let code = (bytes[at] == b'%')
            .then(|| bytes.get(at + 1..at + 3))
            .flatten()
            .filter(|hex| hex.iter().all(u8::is_ascii_hexdigit))
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        result.push(code.unwrap_or(bytes[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8(result).unwrap_or_else(|_| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILES: &str =
        "README.md\0kb/index.md\0kb/a.md\0kb/sub/b.md\0kb/sub/c d.md\0kb/e.md\0kb/plain.md\0";
    const LINES: &str = "\
README.md:1:# 入口
kb/index.md:1:---
kb/index.md:2:okf_version: \"0.3\"
kb/index.md:3:---
kb/index.md:5:- [a](a.md)
kb/a.md:1:---
kb/a.md:2:type: Decision
kb/a.md:3:title: \"決定 A\"
kb/a.md:4:description: /sub/b.md
kb/a.md:5:depends:
kb/a.md:6:  - /sub/c%20d.md#x
kb/a.md:7:sources:
kb/a.md:8:  - resource: share:x/y.md
kb/a.md:9:    title: /e.md
kb/a.md:9:  - resource: /sub/c%20d.md
kb/a.md:10:---
kb/a.md:11:# 見出し
kb/a.md:12:[b](sub/b.md) と [b](sub/b.md#y)、[外](../README.md)、`[e](e.md)`
kb/a.md:13:```
kb/a.md:14:[e](e.md)
kb/a.md:15:```
kb/a.md:16:[ない](gone.md) [ない](gone.md) [型なし](plain.md) [web](https://example.com/z.md)
kb/sub/b.md:1:---
kb/sub/b.md:2:type: Spec
kb/sub/b.md:3:---
kb/sub/b.md:4:# 見出し B
kb/sub/b.md:5:[a](../a.md \"題\") [c](<c d.md>) [自分](b.md)
kb/sub/c d.md:1:---
kb/sub/c d.md:2:type: Spec
kb/sub/c d.md:3:related: [/a.md, '/sub/b.md']
kb/sub/c d.md:4:---
kb/e.md:1:---
kb/e.md:2:type: Note
kb/e.md:3:---
kb/plain.md:1:# type なし
";

    #[test]
    fn reads_links_between_pages() {
        let links = parse(FILES, LINES).unwrap();
        assert_eq!(links.root, "kb");
        let pages: Vec<(&str, &str, &str)> = links
            .pages
            .iter()
            .map(|p| (p.inner.as_str(), p.title.as_str(), p.kind.as_str()))
            .collect();
        assert_eq!(
            pages,
            [
                ("a.md", "決定 A", "Decision"),
                ("sub/b.md", "見出し B", "Spec"),
                ("sub/c d.md", "c d", "Spec"),
                ("e.md", "e", "Note"),
            ]
        );
        let found: Vec<_> = links
            .links
            .iter()
            .map(|link| (link.from, link.to, Vec::from_iter(link.places.clone())))
            .collect();
        let key = |name: &str| Place::Key(name.into());
        assert_eq!(
            found,
            [
                // 同じページを何か所に書いても 1 つにまとめ、書いてあった場所をすべて持つ
                (0, 2, vec![key("depends"), key("sources")]),
                (0, 1, vec![Place::Body]),
                (1, 0, vec![Place::Body]),
                (1, 2, vec![Place::Body]),
                (2, 0, vec![key("related")]),
                (2, 1, vec![key("related")]),
            ]
        );
        assert_eq!(links.missing, [("kb/a.md".into(), "gone.md".into())]);
    }

    #[test]
    fn counts_the_same_pages_as_the_summary() {
        let pages = parse_pages(LINES);
        let summary = super::super::summarize(&find_bundles(&pages)).unwrap();
        assert_eq!(parse(FILES, LINES).unwrap().pages.len(), summary.pages);
        assert_eq!(parse("README.md\0", "README.md:1:# 入口\n"), None);
    }

    #[test]
    fn resolves_paths_inside_the_repository() {
        assert_eq!(resolve("kb", "kb/a.md", "/x.md"), ["kb/x.md", "x.md"]);
        assert_eq!(resolve("", "a.md", "./b/../c.md"), ["c.md"]);
        assert!(resolve("", "a.md", "../c.md").is_empty());
        assert_eq!(decode("%E3%81%82%zz%"), "あ%zz%");
    }
}
