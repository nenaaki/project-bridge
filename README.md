# project-bridge

Windows 用の常駐型デスクトップアプリです（Rust 製、GUI は [GPUI](https://gpui.rs)）。

起動するとタスクトレイ（通知領域）に常駐し、次の 3 つのサービスにアクセスできるかを確かめて表示します。

| サービス | 確かめる方法 | 認証の手段 |
|---|---|---|
| **Claude** | Claude Code の CLI（`claude auth status`）。API ではなくサブスク（claude.ai のアカウント）で使えるかを見る | Claude Code に claude.ai のアカウントでログインしておく |
| **GitHub** | GitHub CLI（`gh auth status`） | gh のブラウザログイン（デバイスフロー）。アプリから始められる |
| **Backlog** | Backlog API（`/api/v2/users/myself`） | 個人の API キー。標準ブラウザで発行してアプリに貼る |

> [!NOTE]
> アプリの目的や、今後どんな機能を載せるかはまだ決まっていません。いまあるのは、上の 3 サービスへの接続を確かめる部分です。

## 目次

- [できること](#できること)
- [動かすのに必要なもの](#動かすのに必要なもの)
- [セットアップ](#セットアップ)
- [ビルドと実行](#ビルドと実行)
- [使い方](#使い方)
- [認証情報の扱い](#認証情報の扱い)
- [フォルダ構成](#フォルダ構成)
- [開発](#開発)
- [困ったとき](#困ったとき)

## できること

- **タスクトレイに常駐する**
  - 起動するとウィンドウとトレイアイコンが出ます。
  - ウィンドウを × で閉じてもアプリは終わらず、トレイに残ります。
  - トレイアイコンを左クリックするか、右クリックメニューの「ウィンドウを表示」でウィンドウを開き直せます。
  - 終えるときは右クリックメニューの「終了」を選びます。
  - アイコンにマウスを乗せると、確認結果が `Claude ✓  GitHub ✓  Backlog ✗` の形で出ます。
- **Claude のサブスクを使えるか確かめる**
  - claude.ai のアカウント（Pro・Max・Team など）でログインしていれば「使えます」と表示し、プラン名も出します。
  - 次の場合は「サブスクではない」と表示します。
    - API キー（環境変数 `ANTHROPIC_API_KEY` など）で認証している。この場合、Claude Code はサブスクより API キーを優先します。
    - Bedrock・Vertex などのクラウド経由で使う設定にしている。
- **GitHub にアクセスできるか確かめる**
  - ログインしていない、またはトークンが失効しているときは「ブラウザでログイン」ボタンが出ます。
  - アクセスできるときは、**アクセスできるリポジトリの一覧**を出します（[下を参照](#github-のリポジトリ一覧)）。
- **Backlog に API キーで接続する**
  - スペースと API キーを入れると、API を呼んでキーが使えるかを確かめます。
  - 使えたものだけを Windows の資格情報マネージャーに保存します。
- 認証には WebView を使いません。ブラウザが要るときは、いつも使っている標準ブラウザで開きます。

## 動かすのに必要なもの

Windows 11（x64）で動作を確かめています。

### ビルドに要るもの

| もの | 版 | 何のために要るか |
|---|---|---|
| [Rust](https://rustup.rs)（rustup） | ツールチェーンは **1.100**（`rust-toolchain.toml` で固定） | gpui 0.3.0 が Rust 1.97 では未安定の機能を使うため、1.100 が要る |
| Rust のターゲット | `x86_64-pc-windows-gnu` | この組み合わせで確かめている |
| [WinLibs](https://winlibs.com)（MinGW-w64 の gcc 一式） | 16.2.0（POSIX スレッド・UCRT 版） | リンクと、gpui がマニフェストを埋め込むのに使う `windres` のため |
| Windows SDK | 10.0.26100（デスクトップ C++ x64 の部分だけでよい） | gpui の描画部分（Direct3D 11）がビルド時にシェーダーを `fxc.exe` でコンパイルするため |

### 実行時に要るもの

| もの | 何のために要るか |
|---|---|
| [Claude Code](https://claude.com/claude-code)（`claude` コマンド） | Claude のサブスクを確かめるため |
| [GitHub CLI](https://cli.github.com)（`gh` コマンド） | GitHub のログイン状態を確かめ、ブラウザログインするため |
| ネットワーク | Backlog API を呼ぶため |

どちらのコマンドも PATH から探します。npm で入れた `claude.cmd` のようなバッチファイルでも、そのまま呼べます。見つからないときは、アプリの画面に「インストールしてください」と出ます。

## セットアップ

PowerShell での例です。

```powershell
# 1. Rust（rustup）。入っていなければ
winget install Rustlang.Rustup

# 2. WinLibs（gcc・windres）。入れたあと、mingw64\bin が PATH に入っていることを確かめる
winget install BrechtSanders.WinLibs.POSIX.UCRT

# 3. Windows SDK（管理者権限の確認が出る。デスクトップ C++ x64 の部分だけ入れる）
winget install --id Microsoft.WindowsSDK.10.0.26100 --override "/features OptionId.DesktopCPPx64 /quiet /norestart"

# 4. 実行時に使う CLI
winget install GitHub.cli
npm install -g @anthropic-ai/claude-code
```

最初に `cargo` を呼んだときに、`rust-toolchain.toml` に書いた Rust 1.100 を rustup が自動で入れます。

入れたあと、次のコマンドで確かめられます。

```powershell
rustc --version          # rustc 1.100.x と出ればよい（このフォルダの中で実行する）
windres --version        # WinLibs の windres が見つかればよい
Test-Path "C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe"   # True ならよい
claude --version
gh --version
```

### 各サービスへのログイン

- **Claude**：`claude` を起動して `/login` で claude.ai のアカウントにログインします。API キーの環境変数を設定していると、そちらが優先されてサブスクは使われません。
- **GitHub**：アプリの「ブラウザでログイン」から行えます。ターミナルで `gh auth login --web` を実行しても同じです。
- **Backlog**：アプリの画面で設定します（[使い方](#backlog-に接続する)を参照）。

## ビルドと実行

```powershell
cargo run              # デバッグビルドで起動する（コンソール窓も出る）
cargo build --release  # リリースビルド。コンソール窓を出さない
```

リリースビルドの実行ファイルは `target\release\project-bridge.exe` にできます。

## 使い方

### 常駐とウィンドウ

起動するとウィンドウが開き、3 つのサービスの確認が裏で始まります。結果は次の色で表示されます。

- 緑：使える
- 赤：使えない・設定が要る

| 操作 | どうなるか |
|---|---|
| ウィンドウの × | ウィンドウが閉じ、アプリはトレイに残る |
| トレイアイコンを左クリック | ウィンドウが開く（開いていれば前に出る） |
| トレイアイコンを右クリック →「ウィンドウを表示」 | 同上 |
| トレイアイコンを右クリック →「終了」 | アプリが終わる |
| 各欄の「再確認」 | その場で確かめ直す |

> [!TIP]
> Windows 11 では、新しいアプリのトレイアイコンは既定でタスクバーの「^」（隠れているインジケーター）の中に入ります。いつも見えるようにしたいときは、アイコンをそこからタスクバーへドラッグしてください。

### GitHub にログインする

1. GitHub の欄の「ブラウザでログイン」を押します。
2. 標準ブラウザで `https://github.com/login/device` が開き、アプリにワンタイムコード（`XXXX-XXXX`）が表示されます。コードはクリップボードにもコピーされています。
3. ブラウザでコードを入力して承認すると、アプリが自動で確かめ直します。

### GitHub のリポジトリ一覧

GitHub にアクセスできると、GitHub の欄に「アクセスできるリポジトリ（N 件）」の一覧が出ます。URL を入れなくても、gh のトークンで GitHub API（`GET /user/repos`）を呼んで取ってきます。

- **対象:** 自分のリポジトリ、コラボレーターとして招かれたリポジトリ、所属している組織のリポジトリ。
- **並び:** 最近 push された順。
- **各行の表示:** `owner/name`、説明、それから札が 3 つ付きます。
  - 持ち主：組織 / 個人
  - 自分の権限：管理者・メンテナー・書き込み・トリアージ・読み取り
  - 公開 / 非公開
- **操作:** 行をクリックすると、そのリポジトリを標準ブラウザで開きます。最新の状態に取り直すときは「一覧を更新」を押します。

> [!NOTE]
> 次のリポジトリは一覧に出ません。
> - SAML SSO を使っている組織のリポジトリで、gh のトークンをその組織向けに承認していないもの
> - gh（GitHub CLI）の利用を制限している組織のリポジトリ
> - 他人の公開リポジトリ（誰でも読めるが、「自分が関わるもの」には入らないため）

### Backlog に接続する

1. 「スペース」に、使っている Backlog のアドレスを入れます。
   - `example.backlog.jp` のようなホスト名でも、ブラウザからコピーした URL でも構いません。
   - 受け付けるのは `*.backlog.jp`・`*.backlog.com`・`*.backlogtool.com` だけです。API キーをほかのサイトへ送らないための制限です。
2. 「API キーを発行」を押すと、標準ブラウザでそのスペースの「個人設定 > API」が開きます。そこで API キーを発行してコピーします。
3. 「API キー」の欄をクリックし、Ctrl+V で貼り付けます。入力した文字は ● で隠れます。
4. 「保存して確認」を押します。キーが使えれば資格情報マネージャーに保存され、次に起動したときもそのまま接続されます。
5. 接続をやめるときは「接続を解除」を押します。保存した情報が消えます。

> [!NOTE]
> 入力欄は、英数字・Backspace・Ctrl+V だけに対応した簡易版です。日本語入力（IME）、カーソル移動、選択はできません。

## 認証情報の扱い

| サービス | このアプリが持つもの | 保存場所 |
|---|---|---|
| Claude | なし（CLI の出力を読むだけ） | Claude Code が管理 |
| GitHub | なし（gh の出力を読むだけ） | gh が管理（Windows の資格情報マネージャー） |
| Backlog | スペースと API キー | Windows の資格情報マネージャー（名前は `project-bridge` / `backlog`） |

- Backlog の API キーは、確かめて使えると分かったときだけ保存します。
- エラーメッセージに URL が入る場合も、API キーの部分は `***` に伏せて表示します。
- Backlog との通信の TLS には、Windows 標準のもの（SChannel）と Windows の証明書ストアを使います。社内プロキシが独自の証明書を使っていても、Windows がその証明書を信頼していれば通ります。
- 保存した Backlog の情報は、Windows の「資格情報マネージャー」→「Windows 資格情報」でも確認・削除できます。

## フォルダ構成

```
src/
  main.rs          # 入口。画面（GPUI のビュー）、ウィンドウの開閉、トレイとのつなぎ込み
  tray.rs          # タスクトレイのアイコンとメニュー
  claude_auth.rs   # Claude のサブスクを確かめる（claude auth status）
  github_auth.rs   # GitHub のログイン状態・ブラウザログイン（gh auth）・リポジトリ一覧（gh api）
  backlog.rs       # Backlog の API キーの確認と保存
  cli.rs           # 外部コマンドを、コンソール窓を出さずに呼ぶ共通処理
Cargo.toml
rust-toolchain.toml  # Rust 1.100 に固定
CLAUDE.md            # Claude Code 向けの作業メモ
```

### 使っている主なクレート

| クレート | 用途 |
|---|---|
| `gpui` / `gpui_platform` | GUI（Zed から切り出されたもの） |
| `tray-icon` | タスクトレイのアイコンとメニュー |
| `async-channel` | トレイの操作を GPUI 側へ渡す |
| `ureq` | Backlog API を呼ぶ HTTP クライアント（TLS は Windows 標準） |
| `keyring` | Windows の資格情報マネージャーへの保存 |
| `serde` / `serde_json` | CLI の JSON 出力や保存データの読み書き |

## 開発

```powershell
cargo fmt       # 整形
cargo clippy    # lint
cargo test      # テスト
```

変更したら、上の 3 つが通ることを確かめてください。

- テストは、CLI の出力（リポジトリ一覧を含む）の読み取りと、Backlog のスペース名の確かめ方を対象にしています。外部のサービスにはつなぎません。
- GPUI は版ごとに API が変わりやすいので、書く前に使っている版（0.3.0）の [docs.rs](https://docs.rs/gpui) かソースで確かめてください。

## 困ったとき

### `Failed to find the Windows SDK` でビルドが止まる

Windows SDK が入っていません。[セットアップ](#セットアップ)の手順 3 で入れてください。SDK を別の場所に入れた場合は、環境変数 `GPUI_FXC_PATH` に `fxc.exe` のフルパスを指定します。

### `cargo` を呼ぶたびに rustup が `recovering from a partially installed toolchain` と言って失敗する

Rust 1.100 のインストールが途中で止まり、中途半端な状態になっています。複数のターミナルやエディタで同時に `cargo` を起動すると起こることがあります。ほかの `cargo`・`rustup` を止めてから、入れ直してください。

```powershell
rustup toolchain uninstall 1.100
rustup toolchain install 1.100 --profile minimal --component rustfmt,clippy
```

### エディタで `proc macro server error: proc-macro-srv is not running` と出る

rust-analyzer がマクロ展開に使うプログラムは、Rust ツールチェーンの中にあります。ツールチェーンを入れ直している最中などに、それが見つからないと出ます。入れ直しが終わったら、言語サーバーを再起動してください。

- Zed：Ctrl+Shift+P →「editor: restart language server」
- VS Code：Ctrl+Shift+P →「rust-analyzer: Restart server」

### ビルドのたびに `.rsrc merge failure: multiple non-default manifests` という警告が出る

リンカー（MinGW の ld）が出す警告です。実行ファイルを調べたところ、gpui のマニフェスト（高 DPI 対応・Common Controls v6）は正しく入っていて、動作に影響はありません。

### トレイアイコンが見当たらない

タスクバーの「^」（隠れているインジケーター）の中を見てください。

### Claude が「サブスクではなく API キー（ANTHROPIC_API_KEY）で認証しています」と出る

環境変数 `ANTHROPIC_API_KEY` が設定されていると、Claude Code はサブスクより API キーを優先します。サブスクを使うなら、この環境変数を外してアプリを起動し直してください。
