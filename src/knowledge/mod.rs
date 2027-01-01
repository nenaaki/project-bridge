//! リポジトリの中のナレッジ（OKF のバンドル）について、数えればわかる事実だけを集める。
//!
//! 中身の良し悪しや足りないものは判断しない。読むだけで、書き換えない。
//! 対象は Git で管理している `.md` だけ。ファイルを 1 つずつ開かず `git grep` で読むので、WSL のリポジトリでも速い。

mod links;

use std::collections::BTreeMap;
use std::fmt::Write;

use crate::local::Location;
#[cfg(test)]
pub use links::{LinkedPage, PageLink};
pub use links::{Links, Place, read_links};

/// 原本（共有フォルダの資料など）とつながっているかを宣言するキー。バンドルの `index.md` の frontmatter に書く
const SOURCES_KEY: &str = "x-project-sources";
/// 出すバンドルの数の上限
const BUNDLE_LIMIT: usize = 10;

/// 1 つの `.md` の frontmatter のうち、使う項目だけ
#[derive(Debug, Default, PartialEq, Eq)]
struct Page {
    path: String,
    has_type: bool,
    okf_version: Option<String>,
    sources: Option<String>,
}

/// OKF のバンドル
#[derive(Debug, PartialEq, Eq)]
struct Bundle {
    /// リポジトリの一番上からのフォルダ（一番上そのものなら空）
    root: String,
    okf_version: String,
    sources: Option<String>,
    /// すぐ下のフォルダごとの、`type` のあるページの数（直下のページは空の名前）
    pages: BTreeMap<String, usize>,
}

/// 原本との接続の宣言
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sources {
    Connected,
    Detached,
    /// 宣言がないか、わからない値
    Unknown,
}

/// 画面に出す要約
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Summary {
    pub pages: usize,
    pub sources: Sources,
}

/// ナレッジの要約（なければ None。UI スレッドでは呼ばない）
pub fn summary(location: &Location) -> Result<Option<Summary>, String> {
    Ok(summarize(&find_bundles(&read_pages(location)?)))
}

/// テンプレートやテスト用のバンドルもあるので、いちばんページの多いものをそのリポジトリのナレッジとする
fn summarize(bundles: &[Bundle]) -> Option<Summary> {
    bundles
        .iter()
        .map(|bundle| Summary {
            pages: bundle.pages.values().sum(),
            sources: match bundle.sources.as_deref() {
                Some("connected") => Sources::Connected,
                Some("detached") => Sources::Detached,
                _ => Sources::Unknown,
            },
        })
        .max_by_key(|summary| summary.pages)
}

fn read_pages(location: &Location) -> Result<Vec<Page>, String> {
    let output = location.git_grep(&[
        "-nE",
        "-e",
        "^---[[:space:]]*$",
        "-e",
        "^type:",
        "-e",
        "^okf_version:",
        "-e",
        &format!("^{SOURCES_KEY}:"),
        "--",
        "*.md",
    ])?;
    Ok(parse_pages(&output))
}

/// ナレッジの事実を文章にする（UI スレッドでは呼ばない）
pub fn describe(location: &Location) -> Result<String, String> {
    let pages = read_pages(location)?;
    let bundles = find_bundles(&pages);
    if bundles.is_empty() {
        return Ok(format!(
            "okf_version を宣言した index.md はない（type のある .md は {} 件）",
            pages.iter().filter(|p| p.has_type).count()
        ));
    }

    let mut text = String::new();
    for bundle in bundles.iter().take(BUNDLE_LIMIT) {
        if !text.is_empty() {
            text.push('\n');
        }
        let folder = if bundle.root.is_empty() {
            "."
        } else {
            &bundle.root
        };
        let updated = location
            .git(&["log", "-1", "--format=%cs", "--", folder])
            .map(|date| date.trim().to_string())
            .unwrap_or_default();
        text.push_str(&format_bundle(bundle, folder, &updated));
    }
    if bundles.len() > BUNDLE_LIMIT {
        let _ = write!(text, "\nほかに {} か所", bundles.len() - BUNDLE_LIMIT);
    }
    Ok(text)
}

/// `git grep -n` の出力（`パス:行番号:内容`）から、ファイルごとの frontmatter を読む
fn parse_pages(output: &str) -> Vec<Page> {
    let mut pages: Vec<Page> = Vec::new();
    // いま読んでいるファイルの frontmatter の中にいるか
    let mut inside = false;
    for line in output.lines() {
        let Some((path, rest)) = line.split_once(".md:") else {
            continue;
        };
        let Some((number, text)) = rest.split_once(':') else {
            continue;
        };
        let path = format!("{path}.md");
        if pages.last().is_none_or(|page| page.path != path) {
            // frontmatter は、1 行目の --- で始まるものだけ
            inside = number == "1" && text.starts_with("---");
            pages.push(Page {
                path,
                ..Page::default()
            });
            continue;
        }
        if !inside {
            continue;
        }
        if text.starts_with("---") {
            inside = false;
            continue;
        }
        let Some((key, value)) = text.split_once(':') else {
            continue;
        };
        let (Some(value), Some(page)) = (scalar(value), pages.last_mut()) else {
            continue;
        };
        match key {
            "type" => page.has_type = true,
            "okf_version" => page.okf_version = Some(value),
            SOURCES_KEY => page.sources = Some(value),
            _ => {}
        }
    }
    pages
}

/// YAML の 1 行の値から、引用符と後ろのコメントを外す（空なら None）
fn scalar(value: &str) -> Option<String> {
    let value = value.trim();
    let value = match value.chars().next()? {
        quote @ ('"' | '\'') => value[1..].split(quote).next()?,
        '#' => "",
        _ => value.split(" #").next()?.trim_end(),
    };
    (!value.is_empty()).then(|| value.to_string())
}

/// `okf_version` を宣言した `index.md` のあるフォルダをバンドルとし、その中のページを数える
fn find_bundles(pages: &[Page]) -> Vec<Bundle> {
    let mut bundles: Vec<Bundle> = pages
        .iter()
        .filter_map(|page| {
            let root = match page.path.as_str() {
                "index.md" => "",
                path => path.strip_suffix("/index.md")?,
            };
            Some(Bundle {
                root: root.to_string(),
                okf_version: page.okf_version.clone()?,
                sources: page.sources.clone(),
                pages: BTreeMap::new(),
            })
        })
        .collect();

    let roots: Vec<String> = bundles.iter().map(|bundle| bundle.root.clone()).collect();
    for page in pages.iter().filter(|page| page.has_type) {
        if let Some((owner, inner)) = place_in(&roots, &page.path) {
            let folder = inner.split_once('/').map_or("", |(folder, _)| folder);
            *bundles[owner].pages.entry(folder.to_string()).or_default() += 1;
        }
    }
    bundles
}

/// ページの入るバンドルの番号と、その中での場所。ページとして数えないものは None
fn place_in<'a>(roots: &[String], path: &'a str) -> Option<(usize, &'a str)> {
    // 入れ子になっていたら、いちばん内側のバンドルのページとする
    let (owner, inner) = roots
        .iter()
        .enumerate()
        .filter_map(|(i, root)| {
            let inner = if root.is_empty() {
                path
            } else {
                path.strip_prefix(root.as_str())?.strip_prefix('/')?
            };
            Some((i, inner))
        })
        .max_by_key(|(i, _)| roots[*i].len())?;
    let name = inner.rsplit('/').next().unwrap_or(inner);
    // OKF では、予約された名前と . で始まる名前は、ページとして数えない
    let skipped =
        matches!(name, "index.md" | "log.md") || inner.split('/').any(|s| s.starts_with('.'));
    (!skipped).then_some((owner, inner))
}

fn format_bundle(bundle: &Bundle, folder: &str, updated: &str) -> String {
    let sources = match bundle.sources.as_deref() {
        Some("connected") => "接続中（connected）".to_string(),
        Some("detached") => {
            "切り離し済み（detached）。原本が見つからなくても正常で、ナレッジを正とする".to_string()
        }
        Some(other) => format!("わからない値（{other}）"),
        None => format!("宣言なし（index.md に {SOURCES_KEY} がない）"),
    };
    let mut counts: Vec<(&String, &usize)> = bundle.pages.iter().collect();
    counts.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    let counts: Vec<String> = counts
        .into_iter()
        .map(|(folder, count)| {
            let folder = if folder.is_empty() { "直下" } else { folder };
            format!("{folder} {count}")
        })
        .collect();
    let mut text = format!(
        "- {folder}: OKF {}、{} ページ、最後の更新 {}\n  原本との接続: {sources}",
        bundle.okf_version,
        bundle.pages.values().sum::<usize>(),
        if updated.is_empty() {
            "不明（未コミット）"
        } else {
            updated
        },
    );
    if !counts.is_empty() {
        let _ = write!(text, "\n  内訳: {}", counts.join("、"));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUTPUT: &str = "\
README.md:3:type: 本文の中の行
README.md:9:---
docs/note.md:1:---
docs/note.md:4:---
docs/note.md:8:type: frontmatter の外
kb/index.md:1:---
kb/index.md:2:okf_version: \"0.3\" # 版
kb/index.md:3:x-project-sources: detached
kb/index.md:4:type: Index
kb/index.md:5:---
kb/specs/a:b.md:1:---
kb/specs/a:b.md:2:type: Spec
kb/specs/a:b.md:5:---
kb/specs/deep/b.md:1:---
kb/specs/deep/b.md:2:type: 'Spec'
kb/specs/empty.md:1:---
kb/specs/empty.md:2:type:
kb/top.md:1:---
kb/top.md:2:type: Note
kb/.draft/c.md:1:---
kb/.draft/c.md:2:type: Note
kb/inner/index.md:1:---
kb/inner/index.md:2:okf_version: 0.2
kb/inner/d.md:1:---
kb/inner/d.md:2:type: Note
kb2/e.md:1:---
kb2/e.md:2:type: Note
";

    #[test]
    fn counts_pages_in_bundles() {
        let pages = parse_pages(OUTPUT);
        let typed: Vec<&str> = pages
            .iter()
            .filter(|p| p.has_type)
            .map(|p| p.path.as_str())
            .collect();
        assert!(!typed.contains(&"README.md"));
        assert!(!typed.contains(&"docs/note.md"));
        assert!(!typed.contains(&"kb/specs/empty.md"));

        let bundles = find_bundles(&pages);
        assert_eq!(bundles.len(), 2);
        assert_eq!(bundles[0].root, "kb");
        assert_eq!(bundles[0].okf_version, "0.3");
        assert_eq!(bundles[0].sources.as_deref(), Some("detached"));
        assert_eq!(
            bundles[0].pages,
            BTreeMap::from([("".into(), 1), ("specs".into(), 2)])
        );
        assert_eq!(bundles[1].root, "kb/inner");
        assert_eq!(bundles[1].okf_version, "0.2");
        assert_eq!(bundles[1].pages, BTreeMap::from([("".into(), 1)]));
    }

    #[test]
    fn describes_bundle_without_judging() {
        let bundles = find_bundles(&parse_pages(OUTPUT));
        let text = format_bundle(&bundles[0], "kb", "2026-01-02");
        assert!(text.starts_with("- kb: OKF 0.3、3 ページ、最後の更新 2026-01-02"));
        assert!(text.contains("切り離し済み（detached）"));
        assert!(text.ends_with("内訳: specs 2、直下 1"));
        assert!(format_bundle(&bundles[1], "kb/inner", "").contains("宣言なし"));
    }

    #[test]
    fn summarizes_largest_bundle() {
        assert_eq!(
            summarize(&find_bundles(&parse_pages(OUTPUT))),
            Some(Summary {
                pages: 3,
                sources: Sources::Detached
            })
        );
        assert_eq!(summarize(&[]), None);
    }

    #[test]
    fn reads_scalars() {
        assert_eq!(scalar(" \"0.3\" # x").as_deref(), Some("0.3"));
        assert_eq!(scalar(" detached # x").as_deref(), Some("detached"));
        assert_eq!(scalar(" C#").as_deref(), Some("C#"));
        assert_eq!(scalar(" # x"), None);
        assert_eq!(scalar(" ''"), None);
        assert_eq!(scalar(""), None);
    }
}
