---
okf_version: "0.3"
title: project-bridge のナレッジ
description: project-bridge で何をしたいか、何をどう決めたか、どう実装したか
x-project-sources: detached
---

# project-bridge のナレッジ

利用者の要望と、開発中のやり取り、コードから書き起こしたもの。操作のしかたは [README](../README.md)、作業の決まりは [CLAUDE.md](../CLAUDE.md) にあり、ここには**意図・理由・仕組み**を書く。

食い違いを見つけたら、動きはコードを、意図はこのナレッジを正とし、どちらかを直す。

## 何をしたいか

- [目的と役割の分担](requirements/purpose.md)
- [方針と、持たせないもの](requirements/principles.md)
- [残っていること・確かめていないこと](requirements/open-items.md)

## 何をどう決めたか

- [ポートを開かない MCP ゲートウェイ](decisions/mcp-gateway.md)
- [アプリは 1 つだけ動かし、要るときに自動で起動する](decisions/auto-start.md)
- [ふだん使う版をビルドの場所と分けて置く](decisions/installed-copy.md)
- [評価せず、事実だけを渡す](decisions/facts-only.md)
- [原本との接続はプロジェクトの状態](decisions/project-sources.md)
- [ナレッジのつながりを図で見せる](decisions/knowledge-map.md)
- [作業場所から Claude Code とエディタを起動する](decisions/launch-tools.md)
- [エディタはコマンドで登録し、AI の登録は利用者が承認する](decisions/editor-commands.md)
- [案件の設定は AI と相談し、画面で承認して反映する](decisions/settings-proposals.md)
- [定時に実行するプロンプトを、案件ごとに設定する](decisions/scheduled-prompts.md)
- [Backlog の認証は OAuth 2.0 を加える](decisions/backlog-oauth.md)
- [ローカルリポジトリと WSL の扱い](decisions/local-repos.md)
- [まとめる単位は案件](decisions/case-as-unit.md)
- [線は 1 本ずつ持ち、箱はアプリが並べる](decisions/links-and-layout.md)
- [Backlog の使い方を属性で伝える](decisions/project-usage.md)
- [タスク管理に Backlog か GitHub の Issue を選ぶ](decisions/task-management.md)
- [作業報告のもとをリポジトリごとに決める](decisions/report-basis.md)
- [GitHub のルールは読むだけにする](decisions/github-rules.md)
- [ブランチと PR の運用をリポジトリごとに選ぶ](decisions/workflow.md)

## どう実装したか

- [全体の構成](designs/architecture.md)
- [MCP のツールと依頼の流れ](designs/mcp-tools.md)
- [データと保存](designs/data-and-storage.md)
- [Backlog との通信](designs/backlog-access.md)
- [案件の画面](designs/case-screen.md)
- [GPUI と開発環境の注意点](designs/gpui-and-build.md)

## どう確かめるか

- [確かめ方と、その範囲](tests/verification.md)

経緯は [log.md](log.md) にある。
