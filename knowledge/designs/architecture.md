---
type: Design
title: 全体の構成
description: プロセス、モジュールの分担、スレッドの使い方
status: stable
---

# 全体の構成

## プロセス

```text
Claude Code（Windows ／ WSL）
   │ 標準入出力（MCP）
project-bridge-mcp.exe … 中継コマンド。Claude Code が起動する
   │ 名前付きパイプ（ポートは使わない）
project-bridge.exe … タスクトレイに常駐するアプリ
   ├─ Backlog API … ureq（https）
   ├─ GitHub …… gh を呼ぶ
   ├─ Claude の確認 … claude を呼ぶ
   └─ ローカルリポジトリ … git を呼ぶ（WSL の中は wsl 越し）
```

実行ファイルは 2 つで、同じフォルダに置く。分けた理由は [MCP ゲートウェイの決定](../decisions/mcp-gateway.md)にある。

## モジュールの分担

| 役割 | ファイル |
|---|---|
| 2 つの実行ファイルの共通部分 | `ipc.rs`（パイプ）、`mcp.rs`（MCP のやり取りとツールの一覧） |
| 中継コマンド | `bin/project-bridge-mcp.rs` |
| ツールの実行 | `gateway.rs`（いまの案件を決める）、`backlog_issues.rs`、`github_issues.rs`、`knowledge.rs`、`github_rules.rs` |
| 接続と認証 | `claude_auth.rs`、`github_auth.rs`、`backlog.rs`、`backlog_oauth.rs` |
| 案件のデータ | `cases.rs`、`project_usage.rs`、`workflow.rs`、`local_repos.rs`、`store.rs` |
| 画面 | `main.rs`、`case_view.rs`、`case_drag.rs`、`case_map.rs`、`text_input.rs`、`scroll.rs`、`tray.rs` |
| 外部コマンドの呼び出し | `cli.rs`、`github_api.rs`（GitHub への問い合わせ。読むだけ） |

`case_map.rs` と `scroll.rs` は計算だけを持ち、画面がなくてもテストできる。

## スレッド

- 画面とトレイは、同じメインスレッドで動く。トレイの操作は、非同期チャネルで画面側に渡す
- 通信と外部コマンドは、`MainView::run_in_background` で裏のスレッドに回す
- ツールの依頼は、画面とは別のスレッドで受け、1 件ごとにスレッドを分ける。設定は依頼のたびにファイルから読むので、画面での変更がすぐ反映される

## 外部コマンド

`cli.rs` に集め、コンソール窓を出さずに呼ぶ。npm で入れた `claude.cmd` のようなバッチファイルは、`cmd /C` 越しに呼ぶ。

gh と claude に任せることで、GitHub のトークンも Claude の認証情報もアプリが持たずに済む。
