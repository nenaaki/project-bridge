---
type: Design
title: データと保存
description: 案件のデータの形、保存先、版の移し替え
status: stable
---

# データと保存

## 保存先

| 保存先 | 中身 |
|---|---|
| `%APPDATA%\project-bridge\cases.json` | 案件（いまの版は 6） |
| `%APPDATA%\project-bridge\local_repos.json` | リポジトリの作業場所（いまの版は 1） |
| `%APPDATA%\project-bridge\launch.json` | [作業場所から起動するもの](../decisions/launch-tools.md)と、[登録したエディタ](../decisions/editor-commands.md)（いまの版は 2） |
| `%APPDATA%\project-bridge\schedules.json` | [定時に実行するプロンプト](../decisions/scheduled-prompts.md)の予定（いまの版は 1） |
| `%APPDATA%\project-bridge\schedule_history.json` | 定時実行の履歴。予定ごとに新しい 20 件（いまの版は 1） |
| `%APPDATA%\project-bridge\links.json` | 前の版の関連付け。最初に 1 回だけ読み、消さない |
| `%APPDATA%\project-bridge\log.txt` | 起動・終了・エラーの記録。256 KB を超えたら、次の起動で `log.old.txt` に移す |
| Windows の資格情報マネージャー | Backlog の認証情報（[Backlog との通信](backlog-access.md)） |

案件は秘密情報ではないが、組織名などが入るのでリポジトリの中には置かない。

## 案件（`Case`）

```text
Case
├─ projects       Backlog のプロジェクト。usage に使い方を持つ
├─ repos          GitHub のリポジトリ
├─ issues         GitHub の Issue をタスク管理に使うリポジトリの ID
├─ shares         共有フォルダの場所
├─ project_links  プロジェクト ↔ リポジトリの線
├─ share_links    共有フォルダ ↔ リポジトリの線
├─ share_names    共有フォルダの変数名（付けたものだけ）
├─ reports        リポジトリごとの、作業報告のもと
└─ workflows      リポジトリごとの、ブランチと PR の運用（既定から変えたものだけ）
```

守っている決まりは次のとおり。

- リポジトリは GitHub の ID で、プロジェクトはスペースと ID で見分ける。名前やキーは変えられることがあるので、表示用の控えとする
- リポジトリは 1 つの案件にだけ入る。ほかの案件に足すと移る
- 線は、両端が案件に入っているものだけが残る
- 共有フォルダの変数名は、案件の中で重ならない（大文字と小文字は区別しない）。共有フォルダを外せば名前も消える
- 作業報告のもとが Backlog なら、必ずその線がある。線が消えれば設定も消える。Issue なら、必ず `issues` に入っている

線と作業報告の決まりは `Case::drop_dangling_links` にまとめてある。中身を変える処理を足すときは、これを通す。

## 版の移し替え

| 版 | 変わったこと | 読むとき |
|---|---|---|
| 1 | 線がない | 案件の中のものをすべてつなぐ |
| 2 | 線を 1 本ずつ持つ | 使い方を未設定にする |
| 3 | プロジェクトに使い方が付く | 作業報告のもとを未設定にする |
| 4 | リポジトリに作業報告のもとが付く | 運用を既定にする |
| 5 | リポジトリに運用が付く | 作業報告のもとにしている Issue を、タスク管理に入れる |
| 6 | Issue をタスク管理に入れられる | そのまま |

形を変えたら `cases/file.rs` の `FILE_VERSION` を上げる。新しい版で書かれたファイルは読まずに断るので、古いアプリが新しい項目を消すことはない。

## ログ

アプリがいつの間にか止まっていることがあり、理由がわからなかったので加えた（GitHub の Issue #8）。

- 正しく終わったときは、最後の行を「終了」にする。次の起動でそれがなければ、強制終了か異常終了だったと書く。落ちた瞬間に書けない終わり方でも、あとからわかる
- panic は、場所と呼び出しの順だけを書く。文には、処理していた課題の本文などが入ることがあるため
- サービスとのやり取りは書かない。秘密情報や案件の中身を残さないため

## 壊さないための工夫

- 別のファイルに書いてから置き換え、書きかけで壊れないようにする
- 読めなかったときは変更を断る（`refuse_when_broken`）。空の設定で上書きしないため
