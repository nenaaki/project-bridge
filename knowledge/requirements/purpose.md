---
type: Requirement
title: 目的と役割の分担
description: project-bridge で実現したいことと、GitHub・Backlog・共有フォルダの役割
status: stable
---

# 目的と役割の分担

## 目的

AI（Claude Code）が、いま開いているフォルダの案件を取り違えずに理解し、作業できるようにする。

そのために、案件ごとに GitHub・Backlog・ローカルリポジトリ・共有フォルダをまとめ、Claude Code へ必要な情報とツールを渡す。最初は「3 つのサービスにアクセスできるかを確かめる常駐アプリ」として始め、2026-12-30 に MCP ゲートウェイとしての目的が決まった。

## 情報の置き場所

利用者が最も重視しているのは、GitHub のリポジトリの中のナレッジベースである。

| 置き場所 | 置くもの | AI にとっての意味 |
|---|---|---|
| リポジトリのナレッジ | 要件・仕様・設計・テスト。確定した知識 | 読んで案件を理解する |
| タスク管理（Backlog か GitHub の Issue） | タスク、それに関する問答、自動で処理すべきこと | 何をするか、何が決まっていないかを知る |
| 共有フォルダ | ナレッジのもとになる資料（原本） | 有益なものだけを人が選んでナレッジに取り込む |
| ローカルリポジトリ | 作業中のコード | いまの作業の状態を知る |

Backlog は、PM とチームのメンバーをつなぐ場所でもある。

## 使われ方

1. 利用者が画面で案件を作り、4 つの置き場所をつなぐ
2. 案件の作業場所で Claude Code を開く
3. 「このプロジェクトの課題を見せて」のように頼む。どの案件かは説明しなくてよい

## 利用者の要望と、応えた形

| 要望 | 応えた形 |
|---|---|
| API ではなく、Claude のサブスクで使えるかを確かめたい | `claude auth status` を読む |
| 認証に WebView を使わず、標準ブラウザを使いたい | gh のデバイスフローと、[OAuth 2.0](../decisions/backlog-oauth.md) |
| 常駐させたい | ウィンドウを閉じてもタスクトレイに残る |
| MCP ゲートウェイのような機能を持たせたい | [中継コマンドと名前付きパイプ](../decisions/mcp-gateway.md) |
| AI がプロジェクトの状態を判断する情報を渡したい | [`project_status`](../decisions/facts-only.md) |
| Backlog・GitHub・ローカル・共有フォルダの関係を直感的にしたい | [案件](../decisions/case-as-unit.md)と[つながりの図](../decisions/links-and-layout.md) |
| Backlog を用途で区別したい | [使い方の属性](../decisions/project-usage.md) |
| タスク管理に Backlog か GitHub の Issue を選びたい | [タスク管理の列](../decisions/task-management.md) |
| 作業報告が何に基づくかを決めたい | [作業報告のもと](../decisions/report-basis.md) |
| ブランチ運用と PR のルールを見たい。書き換えは禁止 | [読むだけのルールの表示](../decisions/github-rules.md) |
| ルールの範囲で PR とブランチの運用を選びたい | [運用の設定](../decisions/workflow.md) |
