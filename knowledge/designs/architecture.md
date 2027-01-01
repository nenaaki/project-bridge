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
   ├─ 定時実行 … claude -p を呼ぶ（アプリが終わると一緒に終わる）
   └─ ローカルリポジトリ … git を呼ぶ（WSL の中は wsl 越し）
```

実行ファイルは 2 つで、同じフォルダに置く。分けた理由は [MCP ゲートウェイの決定](../decisions/mcp-gateway.md)にある。

## モジュールの分担

| 役割 | ファイル |
|---|---|
| 2 つの実行ファイルの共通部分 | `ipc.rs`（パイプ）、`instance.rs`（二重起動の防止と、中継コマンドからの起動）、`mcp.rs`（MCP のやり取りとツールの一覧） |
| 中継コマンド | `bin/project-bridge-mcp.rs` |
| ツールの実行 | `gateway/`（いまの案件を決め、返事を作る）、`knowledge/`、`issue_text.rs` |
| サービスごとの通信と認証 | `claude/`、`github/`（問い合わせは `api.rs` に集め、読むだけ）、`backlog/` |
| 案件のデータ | `cases/`、`local/`（作業場所）、`store.rs` |
| 定時実行 | `schedule/`（予定・時刻の計算・実行・履歴） |
| アプリの状態 | `state/`（接続と案件ごとに 1 つの型） |
| 画面 | `main.rs`、`tray.rs`、`ui/`（接続の設定 `settings/`、案件 `case/`、ナレッジの図 `knowledge/`） |
| 外部コマンドの呼び出し | `cli.rs` |

依存は `ui` → `state` → 中の処理の一方向にする。`state/` の型はそれぞれの確認と保存を受け持ち、画面はそれを読んで操作を頼む。逆向きの知らせ（案件が変わった、欄の用が済んだなど）は、GPUI のイベントで伝える。クリックの処理中の Entity を、呼んだ先から触り直すと二重の借用で落ちるため、直接は呼ばない。

図の並べ方（`ui/case/map/layout.rs`）とホイールの振り分け（`ui/scroll.rs` の `Wheel`）は計算だけを持ち、画面がなくてもテストできる。

## スレッド

- 画面とトレイは、同じメインスレッドで動く。トレイの操作は、非同期チャネルで画面側に渡す
- 通信と外部コマンドは、`state/mod.rs` の `run_in_background` で裏のスレッドに回す
- 定時実行は長くかかるので、専用のスレッドで待つ
- ツールの依頼は、画面とは別のスレッドで受け、1 件ごとにスレッドを分ける。設定は依頼のたびにファイルから読むので、画面での変更がすぐ反映される

## 外部コマンド

`cli.rs` に集め、コンソール窓を出さずに呼ぶ。npm で入れた `claude.cmd` のようなバッチファイルは、`cmd /C` 越しに呼ぶ。

gh と claude に任せることで、GitHub のトークンも Claude の認証情報もアプリが持たずに済む。
