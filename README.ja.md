<p align="center">
  <img src="packaging/macos/AppIcon.png" alt="XCast" width="112" height="112">
</p>

# XCast

[English](README.md) · [简体中文](README.zh-CN.md) · [繁體中文](README.zh-TW.md) · [日本語](README.ja.md)

Rust と GPUI で開発した、ローカル利用を優先する macOS ランチャーです。Docker サービスと独立した拡張機能 SDK を必要に応じて利用できます。

XCast は開発中です。Raycast は操作体験の参考としており、完全な機能同等性や Raycast 拡張機能との互換性は保証しません。ランチャーのローカル機能にアカウントは不要です。現在は Mac でのローカル利用とセルフホストによるエコシステムの運用演習を対象とし、公開ホスティングは先送りしています。

## 画面プレビュー

以下は Stitch で作成した macOS クライアントの UI デザインプレビューです（全体像の把握用であり、実際の画面や表記はローカル設定や表示言語によって異なります）。

![XCast メインランチャー — ルート検索、計算・通貨換算、アクションパネル](.stitch/designs/main-launcher.png)

| クリップボード履歴 | フローティング AI チャット |
| --- | --- |
| ![XCast クリップボード履歴](.stitch/designs/clipboard-history.png) | ![XCast フローティング AI チャット](.stitch/designs/floating-ai-chat.png) |

| 設定 — 一般 | 設定 — 拡張機能 |
| --- | --- |
| ![XCast 設定 - 一般](.stitch/designs/settings-general.png) | ![XCast 設定 - 拡張機能](.stitch/designs/settings-extensions.png) |

| 設定 — AI | 設定 — 詳細 |
| --- | --- |
| ![XCast 設定 - AI](.stitch/designs/settings-ai.png) | ![XCast 設定 - 詳細](.stitch/designs/settings-advanced.png) |

## Windows / Linux デスクトッププレビュー

新しい `xcast-launcher` は、ローカルアプリの検索・起動、お気に入り、クイックリンク、スニペット、ノート、計算結果に対応します。macOS と同じ Rust コア、4 言語、ライト／ダーク表示を使用します。Windows/X11 のショートカットは Ctrl+Alt+Space です。Wayland のグローバル呼び出しは未実装です。

```sh
cargo run --locked -p xcast-launcher
```

対象 OS 上でビルドしてください。[セットアップ・ポータブルパッケージ・機能範囲](docs/cross-platform.md)を参照してください。以下の機能表は完全版の **macOS** クライアントについての説明です。プレビューには AI、同期、Docker 拡張機能、クリップボード履歴などのシステム連携はまだ接続されていません。スマートフォン／タブレット版は Windows/Linux の後に実装予定で、現在は未提供です。CI の成果物は未署名の開発ビルドであり、実機検証済みのリリースではありません。

## 機能

| 分野 | 現在の機能 |
| --- | --- |
| ランチャー | アプリ検索、お気に入り、利用履歴、エイリアス、ショートカット設定、ピンイン検索と入力ミスへの対応 |
| ローカルツール | クイックリンク、スニペット、クリップボード履歴、テキスト展開、電卓と計算履歴、Spotlight ファイル検索 |
| インターフェース | ネイティブ検索・アクションパネル、ライト/ダーク表示、3 種類のウィンドウサイズ、4 言語の UI |
| AI | 自分で設定する OpenAI Chat Completions または Anthropic Messages サービス。ストリーミング、会話、明示的に選択したテキスト添付、任意の制限付きツール |
| 拡張機能 | 独立した `@xcast/sdk`、React の List/Grid/Detail/Form ビュー、Docker ランタイム、ホスト機能の利用許可 |
| 任意の同期 | クイックリンク、スニペット、ノート、お気に入り、エイリアス。オプトインのバックグラウンド同期とプライベート同期の E2EE |
| ローカルエコシステム | Docker API、PostgreSQL、OCI 配信、開発者・審査担当者コンソール、通報、安全管理、ローカル npm レジストリ |

詳細は[検証済みの動作と制約](docs/compatibility.md)、[残りの作業](docs/remaining-tasks.md)を参照してください。

## クイックスタート

以下のコマンドはリポジトリのルートで実行します。ビルドには **macOS 14+**、`rust-toolchain.toml` で固定した **Rust 1.99.1**、**Xcode Command Line Tools** が必要です。拡張機能ブリッジには **Node.js 22.15+** が必要です。Docker が必要なのは、コンテナ拡張機能とセルフホストサービスを利用する場合だけです。

```sh
cargo run -p xcast-desktop
```

Node、ブリッジ、ネイティブヘルパーを含む、ローカル用の最適化済みアプリバンドルを作成します。

```sh
scripts/bundle-macos.sh --release --standalone
open target/release/bundle/XCast.app
```

標準ではアドホック署名を使うため、有料の Apple Developer メンバーシップは不要です。**公証はされていません**。macOS で起動の許可が必要になる場合があります。現在の CPU アーキテクチャ向けにビルドされます。ポータブル Node のパスと配布用署名については[パッケージ化とリリースモード](docs/macos-release.md)を参照してください。

### 日常の操作

| ショートカット | 操作 |
| --- | --- |
| Option + Space | XCast の起動中に表示・フォーカス。設定で変更可能 |
| ⌘K | 選択した結果のアクションパネルを開く |
| ⌘L / ⌘S | クイックリンク / スニペットを作成 |
| ⌘E / ⌘D | 対応する選択項目を編集 / 削除 |
| Return / Escape | 実行・確定 / 前のページに戻る |

検索欄が空の場合、お気に入り、候補、コマンド、索引に登録されたすべてのアプリを表示します。XCast は `/Applications`、`/System/Applications`、`/System/Library/CoreServices/Applications`、`~/Applications` を、入れ子のフォルダも含めてスキャンします。アプリバンドルの内部とディレクトリのシンボリックリンクはスキップします。ディスク上の他の場所にあるアプリは対象外です。

「クリップボード履歴」「テキスト展開」「ファイル検索」「計算履歴」を検索すると、それぞれのローカルツールを開けます。クリップボードの取得とテキスト展開は初期状態では無効です。必要に応じて有効にし、対応する macOS の権限を許可してください。

### 表示言語

**XCast 設定 → 一般 → 言語** で **English**、**简体中文**、**繁體中文**、**日本語**、**システムに従う** を選択できます。選択はローカルに保存され、ホスト画面、組み込みコマンド、ホストの許可ダイアログに適用されます。アプリ名、ユーザーのコンテンツ、拡張機能のテキスト、生の診断情報は元の言語のままの場合があります。

4 言語の README は同じ設定手順と制約を扱います。リンク先の技術ガイドは既存の言語のままです。

## 自分の AI サービスを設定する

ローカルの「AI コマンド」に XCast アカウントは不要です。**AI コマンド → AI 設定を開く** を検索し、`~/Library/Application Support/XCast/ai-provider.json` を編集します。

```json
{
  "protocol": "openai",
  "base_url": "",
  "model": "",
  "api_key": ""
}
```

Chat Completions には `openai`、Messages には `anthropic` を指定します。`base_url` は `https://your-gateway.example/v1` のような API のルートです。XCast が `/chat/completions` または `/messages` を付加します。サービスの認証情報を Git や Docker の設定に含めないでください。設定ファイルへのアクセスを制限します。

```sh
chmod 600 "$HOME/Library/Application Support/XCast/ai-provider.json"
```

標準のプロバイダーやモデルはありません。アプリの起動や設定画面を開く操作では AI サービスに接続しません。プロンプトの送信、または明示的なモデル確認でのみリクエストを送ります。送信した内容は設定先のサービスに渡ります。テキスト添付は明示的に選択する必要があります。任意のツールは計算と共有した添付ファイルの検索に限定されます。ローカルの会話履歴は独立した Keychain キーで暗号化します。これはチーム/サーバーの AI およびプライベート同期の E2EE とは別の機能です。[設定、制限、CLI](docs/local-ai.md)を参照してください。

## 任意の Docker サービス

ローカル API、PostgreSQL、OCI レジストリを起動し、デスクトップアプリに接続します。

```sh
python3 scripts/local-cloud.py --connect
```

XCast を再起動するか、**設定 → クラウドサービス** を確認してください。スクリプトは既存の秘密情報とデータボリュームを保持します。接続だけではバックグラウンド同期は有効になりません。同期、チーム、公開機能にはアカウントが必要ですが、ローカルツールはアカウントなしで使えます。

運用コンソールの標準 URL は <http://127.0.0.1:8787/store> です。ポートを変更した場合は実際の Compose マッピングを確認してください。ローカルのデモアカウントを作成し、公開、審査、通報、配信停止、安全管理を演習できます。

```sh
python3 scripts/local-operations.py setup
python3 scripts/local-operations.py status
python3 scripts/local-operations.py rehearse
```

デモの認証情報はローカルの `secrets/local-operations.json` に保存されます。共有やコミットはしないでください。[セルフホスト](docs/self-hosting.md)、[ローカル運用](docs/local-ecosystem.md)、[運用ガイド](docs/ecosystem-operations.md)を参照してください。公衆向けの運用には、別途 TLS、バックアップ、継続的な運用体制が必要です。

## 拡張機能の開発

独立した XCast 拡張機能を作成します。

```sh
node scripts/create-extension.mjs my-tools
```

生成された手順に従って Docker イメージをビルドし、「Docker 拡張機能」から接続してください。実用例として [GitHub リポジトリ検索](extensions/examples/github-search/README.md)を用意しています。

ローカル npm への公開とインストールを検証するには、次を実行します。

```sh
python3 scripts/local-npm.py
```

ローカルの Verdaccio を使います。標準 URL は `http://127.0.0.1:4873` です。新しい拡張機能で SDK のバージョンを固定する場合は、代わりに生成コマンドへ `--registry http://127.0.0.1:4873` を追加してください。SDK は**公開 npm には未公開**です。[SDK ドキュメント](extensions/sdk/README.md)と [Docker ランタイムと権限](docs/docker-extensions.md)を参照してください。

拡張機能のコードは信頼できないものとして扱ってください。ホスト操作には機能の宣言と許可が必要ですが、SDK の検査はコンテナ内のファイルシステムやネットワークを隔離しません。ストアの配信停止は新たな配信を止めます。署名付きの安全管理で管理対象の実行を止めることはできますが、ダウンロード済みのコードを消去したり、XCast の外での手動実行を防ぐことはできません。ストア拡張機能のオフライン実行は、有効な安全スナップショットを最大 24 時間利用できます。[エコシステムの安全上の制約](docs/ecosystem-operations.md)を参照してください。

## データと現在の制約

- ローカルデータの標準保存先は `~/Library/Application Support/XCast/` です。開発時は `XCAST_DATA_DIR` で別のディレクトリを指定できます。実験や移行の前に SQLite データベースをバックアップしてください。
- アカウントのセッションと暗号化キーは macOS Keychain を使います。AI サービスのキーはローカル設定ファイルに保存し、ファイル権限 `0600` が必要です。
- プライベート同期の E2EE は、ローカル SQLite、チーム共有、AI リクエストを暗号化しません。AI 履歴は別途ローカルで暗号化します。バックグラウンド同期はオプトインです。
- 物理キーボード/IME、人による VoiceOver テスト、クリーンな Mac での受け入れテスト、公証は先送りしています。合成性能テストとローカル検証は、すべての Mac での性能や Raycast との完全な同等性を示すものではありません。
- SDK の一般公開、外部開発者による採用、継続的な公開運用は今後の課題です。

## ドキュメント

| テーマ | ガイド |
| --- | --- |
| 現在の範囲と計画 | [互換性](docs/compatibility.md) · [残りの作業](docs/remaining-tasks.md) · [ロードマップ](docs/roadmap.md) |
| ローカルサービスと同期 | [セルフホスト](docs/self-hosting.md) |
| AI サービスとツール | [ローカル AI](docs/local-ai.md) |
| 拡張機能の開発 | [SDK](extensions/sdk/README.md) · [Docker 拡張機能](docs/docker-extensions.md) · [スクリプトコマンド](docs/script-commands.md) |
| 公開と運用 | [レジストリ](docs/extension-registry.md) · [運用](docs/ecosystem-operations.md) · [ローカル npm](docs/local-ecosystem.md) |
| ローカルツール | [クリップボード](docs/clipboard-history.md) · [テキスト展開](docs/text-expansion.md) |
| macOS 連携 | [パッケージ化](docs/macos-release.md) · [更新](docs/automatic-updates.md) · [アクセシビリティ](docs/accessibility.md) |
| 検証 | [受け入れテストの記録](docs/evidence/README.md) |

## 開発時の確認

```sh
cargo test --workspace
cargo build --workspace
npm ci --prefix extensions/bridge
npm test --prefix extensions/bridge
npm test --prefix extensions/runtime
```

## ライセンス

[Apache-2.0](LICENSE)。サードパーティーの拡張機能と同梱依存ライブラリには、それぞれのライセンスが適用されます。
