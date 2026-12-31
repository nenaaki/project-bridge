---
type: Decision
title: Backlog の認証は OAuth 2.0 を加える
description: API キーが使えなくなる見込みへの備えと、localhost での受け取り
status: stable
---

# Backlog の認証は OAuth 2.0 を加える

2026-12-29 に決定。

## 背景

利用者から、API キーが使えなくなりそうだという話があった。Backlog API の認証方式は、API キーと OAuth 2.0 の 2 つである。シングルサインオンは人がログインする方法で、API の認証の代わりにはならない。

## 決定

- OAuth 2.0（Authorization Code Grant）を加える。API キーも残す。両方あれば OAuth を使う
- 許可は標準ブラウザで行い、結果は `http://localhost:48620/callback` で受け取る
- Nulab へのアプリの登録は代表者が 1 回だけ行い、`client_id` と `client_secret` は各自がアプリに 1 回入れる

## 理由

- `client_secret` はトークンの取得にも更新にも必須。公開リポジトリにも実行ファイルにも入れられないので、利用者に入れてもらう。中継サーバーを置けば入力をなくせるが、運用が要る
- `localhost` 宛ての http は PC の外に出ないので、利用者と相談して https にはしなかった。代わりに、待ち受けをログインの間（最長 5 分）だけにし、毎回ランダムな `state` を確かめる
- リダイレクト先は、登録と 1 文字でも違うと許可のページが 404 になる。`127.0.0.1` と `localhost` の違いで実際に起きたため、`localhost` に固定した

## 結果

- ログインと、起動し直したときのトークンの自動更新を、本物のスペースで確かめた
- 更新できなくなったら、一覧に「接続し直す」を出す

実装は [Backlog との通信](../designs/backlog-access.md)。
