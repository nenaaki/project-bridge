# project-bridge

## プロジェクト概要

Windows 用のデスクトップアプリ（Rust）。アプリの目的・機能は `<未設定>`（決まったらここに書く。推測で埋めない）。

## GUI

- Zed から切り出された GUI ライブラリ **GPUI** を使う（crates.io の `gpui`。2026-12-15 時点で 0.3.0、Apache-2.0）
  - リポジトリ: https://github.com/zed-industries/gpui ／ ドキュメント: https://docs.rs/gpui ／ サイト: https://gpui.rs
- 対象は Windows だけ。Linux 向けの既定の feature（`wayland`・`x11`）は要らないので、入れるときは `default-features = false` にして必要な feature（`font-kit`・`windows-manifest` など）だけ選ぶ
- GPUI は版ごとに API が変わりやすい。書く前に、使っている版の docs.rs かリポジトリの examples で API を確かめる（記憶で書かない）
- 部品集（ボタン・入力欄など）が要るときの候補は `gpui-component`。入れるかは利用者と決める

## 環境

- Rust 1.97（edition 2024）
- Windows 11。シェルは PowerShell が主、Bash（Git Bash）も使える

## フォルダ構成

```
src/        # ソースコード（main.rs が入口）
target/     # ビルド成果物（Git 管理外）
```

## よく使うコマンド

```powershell
cargo build          # ビルド
cargo run            # 実行
cargo test           # テスト
cargo fmt            # 整形
cargo clippy         # lint
```

## 約束

- 回答・コメント・コミットメッセージは日本語で書く
- 変更したら `cargo fmt` と `cargo clippy` を通し、`cargo test` が通ることを確かめてから報告する
- 依存クレートを足すときは、何のために入れるかを利用者に伝える
- コミット・push は利用者に頼まれたときだけ行う
