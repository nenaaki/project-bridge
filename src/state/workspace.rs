//! 案件と、この PC の作業場所・共有フォルダ。変えたら、その場で保存する。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gpui::{Context, EventEmitter, PathPromptOptions};

use super::run_in_background;
use crate::cases::{self, Case, Cases, Link, RepoRef, ShareLink};
use crate::claude::clients::Place;
use crate::knowledge;
use crate::local::{self, Folder, LocalRepos, LocalStatus, Location};

/// いまの案件か、その中身が変わった
pub struct CaseChanged;

/// 共有フォルダを 1 つ、いまの案件に入れた（登録したときの書き方のパス）
pub struct ShareAdded(pub String);

/// 作業場所について確かめたこと
pub struct LocalInfo {
    pub status: LocalStatus,
    /// ナレッジの要約（中を見られなかったときは None）
    pub knowledge: Option<Result<Option<knowledge::Summary>, String>>,
}

impl LocalInfo {
    /// UI スレッドでは呼ばない
    fn check(location: &Location, start_wsl: bool) -> Self {
        let status = local::check(location, start_wsl);
        let knowledge =
            matches!(status, LocalStatus::Ready(_)).then(|| knowledge::summary(location));
        Self { status, knowledge }
    }
}

pub struct Workspace {
    cases: Cases,
    /// 案件か作業場所のファイルを読めなかった（上書きしないよう、変更を止める）
    broken: bool,
    /// 選んでいる案件
    selected: Option<u64>,
    /// 注意（保存できなかった、フォルダを加えられなかったなど）
    note: Option<String>,
    /// リポジトリと作業場所の関連付け
    locals: LocalRepos,
    /// 作業場所の状態（入っていなければ確認中）
    local_info: HashMap<Location, LocalInfo>,
    /// 共有フォルダがこの PC にあるか（入っていなければ確認中）
    share_found: HashMap<String, bool>,
    /// 共有フォルダを確かめた回数（後から届いた古い結果を捨てるため）
    share_check: u64,
}

impl EventEmitter<CaseChanged> for Workspace {}
impl EventEmitter<ShareAdded> for Workspace {}

impl Workspace {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut state = Self {
            cases: Cases::default(),
            broken: false,
            selected: None,
            note: None,
            locals: LocalRepos::default(),
            local_info: HashMap::new(),
            share_found: HashMap::new(),
            share_check: 0,
        };
        let locals = local::load();
        let known: Result<Vec<RepoRef>, String> = locals
            .as_ref()
            .map(|locals| locals.repos().cloned().collect())
            .map_err(Clone::clone);
        // ローカルの関連付けを読めないうちに移すと、案件が欠けたまま保存されるので、そのときは移さない
        match known.and_then(cases::load_or_migrate) {
            Ok(saved) => state.cases = saved,
            Err(e) => {
                state.broken = true;
                state.note = Some(e);
            }
        }
        if let Ok(saved) = locals {
            state.locals = saved;
        }
        let locations: Vec<Location> = state.locals.locations().cloned().collect();
        for location in locations {
            state.check_local(location, false, cx);
        }
        state.check_shares(cx);
        state
    }

    pub fn cases(&self) -> &Cases {
        &self.cases
    }

    /// いま出している案件（選んでいなければ先頭）
    pub fn current_case(&self) -> Option<&Case> {
        self.selected
            .and_then(|id| self.cases.get(id))
            .or_else(|| self.cases.iter().next())
    }

    pub fn note(&self) -> Option<&String> {
        self.note.as_ref()
    }

    pub fn set_note(&mut self, note: Option<String>, cx: &mut Context<Self>) {
        self.note = note;
        cx.notify();
    }

    pub fn locations_of(&self, repo_id: u64) -> impl Iterator<Item = &Location> {
        self.locals.locations_of(repo_id)
    }

    pub fn local_info(&self, location: &Location) -> Option<&LocalInfo> {
        self.local_info.get(location)
    }

    /// 共有フォルダがこの PC にあるか（None なら確認中）
    pub fn share_found(&self, share: &str) -> Option<bool> {
        self.share_found.get(share).copied()
    }

    /// 設定を読めていないときは、元のファイルを上書きしないよう変更を断る
    fn refuse_when_broken(&mut self, cx: &mut Context<Self>) -> bool {
        if self.broken {
            self.set_note(
                Some(
                    "設定のファイルを読めていないので、変更できません。ファイルを直してから起動し直してください"
                        .into(),
                ),
                cx,
            );
        }
        self.broken
    }

    /// 案件を変えて保存する
    pub fn edit(&mut self, edit: impl FnOnce(&mut Cases), cx: &mut Context<Self>) {
        if self.refuse_when_broken(cx) {
            return;
        }
        edit(&mut self.cases);
        self.note = cases::save(&self.cases).err();
        cx.emit(CaseChanged);
        cx.notify();
    }

    /// いまの案件を変えて保存する。`edit` には案件の番号も渡す
    pub fn edit_current(&mut self, edit: impl FnOnce(&mut Cases, u64), cx: &mut Context<Self>) {
        if let Some(id) = self.current_case().map(|c| c.id) {
            self.edit(|cases| edit(cases, id), cx);
        }
    }

    pub fn select(&mut self, id: u64, cx: &mut Context<Self>) {
        self.selected = Some(id);
        cx.emit(CaseChanged);
        cx.notify();
    }

    /// 案件を足して選ぶ。足せたら true
    pub fn add_case(&mut self, cx: &mut Context<Self>) -> bool {
        let mut added = None;
        self.edit(|cases| added = Some(cases.add("新しい案件")), cx);
        if added.is_some() {
            self.selected = added;
        }
        added.is_some()
    }

    /// いまの案件を消す（消えるのは、このアプリの登録だけ）
    pub fn remove_case(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.current_case().map(|c| c.id) else {
            return;
        };
        self.selected = None;
        self.edit(|cases| cases.remove(id), cx);
    }

    /// 案件の作業場所と共有フォルダを確かめ直し、作業場所のあるところを返す
    pub fn recheck_case(&mut self, case: &Case, cx: &mut Context<Self>) -> Vec<Place> {
        let locations: Vec<Location> = case
            .repos
            .iter()
            .flat_map(|r| self.locals.locations_of(r.id).cloned())
            .collect();
        let mut places: Vec<Place> = Vec::new();
        for location in locations {
            let place = Place::of(&location);
            if !places.contains(&place) {
                places.push(place);
            }
            self.check_local(location, true, cx);
        }
        self.check_shares(cx);
        places
    }

    /// 作業場所の状態を確かめる。`start_wsl` が false なら、止まっている WSL は起動しない
    pub fn check_local(&mut self, location: Location, start_wsl: bool, cx: &mut Context<Self>) {
        self.local_info.remove(&location);
        let target = location.clone();
        run_in_background(
            cx,
            move || LocalInfo::check(&target, start_wsl),
            move |state, info, _| {
                state.local_info.insert(location, info);
            },
        );
        cx.notify();
    }

    /// フォルダを選んでもらい、そのリポジトリのクローンだと確かめられたら関連付ける
    pub fn choose_local(&mut self, repo: RepoRef, cx: &mut Context<Self>) {
        if self.refuse_when_broken(cx) {
            return;
        }
        self.set_note(None, cx);
        Self::choose_folder("関連付ける", cx, move |state, folder, cx| {
            state.note = Some(format!("{} を確かめています…", folder.display()));
            let target = repo.clone();
            run_in_background(
                cx,
                move || local::inspect(&target, &folder),
                move |state, result, cx| match result {
                    Ok(location) => state.link_local(repo, location, cx),
                    Err(e) => state.note = Some(e),
                },
            );
        });
    }

    /// 確かめ終わった作業場所を登録して保存する
    fn link_local(&mut self, repo: RepoRef, location: Location, cx: &mut Context<Self>) {
        self.locals.link(repo, location.clone());
        self.note = local::save(&self.locals).err();
        self.check_local(location, true, cx);
    }

    /// 作業場所の関連付けを外して保存する（フォルダには触れない）
    pub fn remove_local(&mut self, location: &Location, cx: &mut Context<Self>) {
        if self.refuse_when_broken(cx) {
            return;
        }
        self.locals.unlink(location);
        self.local_info.remove(location);
        self.note = local::save(&self.locals).err();
        cx.notify();
    }

    /// 共有フォルダを選んでもらい、いまの案件に入れる（中は読まない）
    pub fn choose_share(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.current_case().map(|c| c.id) else {
            return;
        };
        Self::choose_folder("追加する", cx, move |state, folder, cx| {
            let added = state.put_share(id, &folder.to_string_lossy(), None, cx);
            state.check_shares(cx);
            if let (Some(share), None) = (added, &state.note) {
                cx.emit(ShareAdded(share));
            }
        });
    }

    /// 共有フォルダを案件に入れ、`repo_id` があればつなぐ
    /// 登録したときの書き方のパスを返す（断られたら None）
    fn put_share(
        &mut self,
        id: u64,
        path: &str,
        repo_id: Option<u64>,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let mut added = None;
        self.edit(
            |cases| {
                added = cases.add_share(id, path);
                if let (Some(share), Some(repo_id)) = (added.clone(), repo_id) {
                    cases.link(id, Link::Share(ShareLink { share, repo_id }));
                }
            },
            cx,
        );
        added
    }

    /// 共有フォルダがあるかを確かめる（あるかどうかだけを見る）
    fn check_shares(&mut self, cx: &mut Context<Self>) {
        let shares: Vec<String> = self.cases.iter().flat_map(|c| c.shares.clone()).collect();
        self.share_check += 1;
        let check = self.share_check;
        run_in_background(
            cx,
            move || {
                shares
                    .into_iter()
                    .map(|path| {
                        let found = Path::new(&path).is_dir();
                        (path, found)
                    })
                    .collect()
            },
            move |state, found, _| {
                // 遅れて届いた古い結果で、あとから入れたフォルダの結果を消さない
                if state.share_check == check {
                    state.share_found = found;
                }
            },
        );
    }

    /// フォルダを 1 つ選んでもらい、選ばれたら `apply` を呼ぶ（やめたら何もしない）
    fn choose_folder(
        prompt: &'static str,
        cx: &mut Context<Self>,
        apply: impl FnOnce(&mut Self, PathBuf, &mut Context<Self>) + 'static,
    ) {
        let selected = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn(async move |this, cx| {
            let result = selected.await;
            this.update(cx, |state, cx| {
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(folder) = paths.into_iter().next() {
                            apply(state, folder, cx);
                        }
                    }
                    Ok(Err(e)) => state.note = Some(format!("フォルダを選べません（{e}）")),
                    _ => {}
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 落とされたフォルダを、作業場所か共有フォルダとして、いまの案件に入れる。
    /// `target` は、フォルダを落とした先のリポジトリ
    pub fn add_folders(
        &mut self,
        paths: Vec<PathBuf>,
        target: Option<RepoRef>,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_when_broken(cx) {
            return;
        }
        let Some((id, repos)) = self.current_case().map(|c| (c.id, c.repos.clone())) else {
            return;
        };
        self.set_note(Some("落としたフォルダを確かめています…".into()), cx);
        let share_target = target.as_ref().map(|repo| repo.id);
        run_in_background(
            cx,
            move || -> Vec<Result<Folder, String>> {
                paths
                    .iter()
                    .map(|path| local::examine(path, &repos, target.as_ref()))
                    .collect()
            },
            move |state, results, cx| {
                let mut errors = Vec::new();
                let mut shares = Vec::new();
                for result in results {
                    state.note = None;
                    match result {
                        Ok(Folder::Local(repo, location)) => state.link_local(repo, location, cx),
                        Ok(Folder::Share(path)) => {
                            shares.extend(state.put_share(id, &path, share_target, cx))
                        }
                        Err(e) => errors.push(e),
                    }
                    errors.extend(state.note.take());
                }
                state.check_shares(cx);
                state.note = (!errors.is_empty()).then(|| errors.join("\n"));
                // まとめて落としたときは、どれの名前かわからなくなるので、始めない
                if let ([share], None) = (shares.as_slice(), &state.note) {
                    cx.emit(ShareAdded(share.clone()));
                }
            },
        );
    }
}
