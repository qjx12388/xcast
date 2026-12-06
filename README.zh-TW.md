<p align="center">
  <img src="packaging/macos/AppIcon.png" alt="XCast" width="112" height="112">
</p>

# XCast

[English](README.md) · [简体中文](README.zh-CN.md) · [繁體中文](README.zh-TW.md) · [日本語](README.ja.md)

以本機使用為優先的 macOS 啟動器，使用 Rust 與 GPUI 建置，可選配 Docker 服務與獨立擴充功能 SDK。

XCast 正在持續開發。Raycast 是體驗參考，目前不承諾完整對齊 Raycast 或相容其擴充功能。啟動器的本機功能無需帳號。目前目標是在本機 Mac 使用，並透過自架服務模擬生態系營運，公網託管暫緩。

## 介面預覽

以下為使用 Stitch 產生的 macOS 用戶端介面設計預覽（供整體視覺概覽；實際介面與文字會隨本機設定與介面語言而異）。

![XCast 主啟動器 — 根搜尋、計算與匯率換算及操作面板](.stitch/designs/main-launcher.png)

| 剪貼簿歷史 | 懸浮 AI 對話 |
| --- | --- |
| ![XCast 剪貼簿歷史](.stitch/designs/clipboard-history.png) | ![XCast 懸浮 AI 對話](.stitch/designs/floating-ai-chat.png) |

| 設定 — 通用 | 設定 — 擴充功能 |
| --- | --- |
| ![XCast 設定 - 通用](.stitch/designs/settings-general.png) | ![XCast 設定 - 擴充功能](.stitch/designs/settings-extensions.png) |

| 設定 — AI | 設定 — 進階 |
| --- | --- |
| ![XCast 設定 - AI](.stitch/designs/settings-ai.png) | ![XCast 設定 - 進階](.stitch/designs/settings-advanced.png) |

## Windows 與 Linux 桌面預覽版

新增 `xcast-launcher` 入口，提供本機應用程式搜尋與啟動、收藏、快速連結、片段、筆記及計算機結果，沿用 macOS 的 Rust 核心、四種介面語言與明暗主題。Windows/X11 預設使用 Ctrl+Alt+Space；Wayland 全域喚起尚未實作。

```sh
cargo run --locked -p xcast-launcher
```

請在目標系統上建置此套件，參閱[平台安裝、可攜套件及功能界線](docs/cross-platform.md)。下方功能表描述完整的 **macOS** 用戶端；預覽版尚未接入 AI、同步、Docker 擴充功能、剪貼簿歷史及其他系統整合。手機和平板用戶端將在 Windows/Linux 之後實作，目前尚未提供。CI 產物屬於開發建置，尚未簽署，也不代表實機驗收通過。

## 功能

| 領域 | 目前能力 |
| --- | --- |
| 啟動器 | 應用程式搜尋、收藏、最近使用、別名、自訂快捷鍵、拼音與容錯比對 |
| 本機工具 | 快速連結、文字片段、剪貼簿歷史、文字展開、計算機與計算歷史、Spotlight 檔案搜尋 |
| 介面 | 原生搜尋與操作面板、深淺色外觀、三種視窗尺寸、四種介面語言 |
| AI | 自行設定 OpenAI Chat Completions 或 Anthropic Messages 服務；串流回覆、對話、明確選取的文字附件與可選的受限工具 |
| 擴充功能 | 獨立 `@xcast/sdk`、React List/Grid/Detail/Form 檢視、Docker 執行環境與主機能力授權 |
| 選用同步 | 快速連結、文字片段、筆記、收藏與別名；主動啟用的背景同步與私人同步端對端加密 |
| 本機生態系 | Docker API、PostgreSQL、OCI 散布、開發者與審核員控制台、檢舉、安全控制和本機 npm 套件庫 |

具體範圍請見[已驗證行為與邊界](docs/compatibility.md)和[待辦事項](docs/remaining-tasks.md)。

## 快速開始

以下指令均在儲存庫根目錄執行。建置需要 **macOS 14+**、`rust-toolchain.toml` 固定的 **Rust 1.99.1** 工具鏈、**Xcode Command Line Tools**，擴充功能橋接需要 **Node.js 22.15+**。只有容器擴充功能和自架服務需要 Docker。

```sh
cargo run -p xcast-desktop
```

建置包含 Node、擴充功能橋接與原生輔助程式的本機最佳化應用程式套件：

```sh
scripts/bundle-macos.sh --release --standalone
open target/release/bundle/XCast.app
```

預設使用 ad-hoc 簽署，無需付費 Apple Developer 會員。應用程式**尚未公證**，macOS 可能要求手動允許開啟。建置以目前 CPU 架構為目標。可攜式 Node 路徑與正式簽署說明請見[封裝與發布模式](docs/macos-release.md)。

### 日常使用

| 快捷鍵 | 操作 |
| --- | --- |
| Option + Space | 在 XCast 執行時顯示或聚焦視窗，可在設定中修改 |
| ⌘K | 開啟所選結果的操作面板 |
| ⌘L / ⌘S | 新增快速連結 / 文字片段 |
| ⌘E / ⌘D | 編輯 / 刪除支援該操作的所選項目 |
| Return / Escape | 執行或確認 / 返回上一頁 |

搜尋框為空時顯示收藏、建議、指令及所有已建立索引的應用程式。XCast 掃描 `/Applications`、`/System/Applications`、`/System/Library/CoreServices/Applications` 和 `~/Applications`，包含巢狀資料夾。掃描會略過應用程式套件內部及目錄符號連結；磁碟其他位置的應用程式不在此掃描範圍內。

搜尋「剪貼簿歷史」「文本擴展」「檔案搜尋」或「計算記錄」即可開啟本機工具。剪貼簿擷取與文字展開預設關閉，需要時再啟用並授予相關 macOS 權限。

### 介面語言

在 **XCast 設定 → 通用 → 語言** 中選擇 **English**、**简体中文**、**繁體中文**、**日本語** 或**跟隨系統**。選擇儲存在本機，套用於主機介面、內建指令與主機授權提示。應用程式名稱、使用者內容、擴充功能撰寫的文字及原始診斷資訊可能保留原語言。

四種 README 涵蓋相同的設定步驟與邊界。連結指向的技術指南保留現有語言。

## 設定自己的 AI 服務

本機「AI 指令」無需 XCast 帳號。搜尋 **AI 指令 → 開啟 AI 設定**，填寫 `~/Library/Application Support/XCast/ai-provider.json`：

```json
{
  "protocol": "openai",
  "base_url": "",
  "model": "",
  "api_key": ""
}
```

Chat Completions 使用 `openai`，Messages 使用 `anthropic`。`base_url` 填寫 API 根路徑，例如 `https://your-gateway.example/v1`；XCast 會附加 `/chat/completions` 或 `/messages`。請勿將服務憑證寫入 Git 或 Docker 設定。保持設定檔私有：

```sh
chmod 600 "$HOME/Library/Application Support/XCast/ai-provider.json"
```

沒有預設服務或模型，啟動應用程式或開啟設定不會探測 AI 服務。只有傳送提示詞或主動檢查模型時才會請求介面。設定的服務會收到提交的內容。文字附件必須明確選取；選用工具僅用於計算及檢索已分享的附件。本機對話歷史使用獨立的 Keychain 金鑰加密。這與團隊/伺服器 AI 及私人同步端對端加密相互獨立。詳見[設定、限制與 CLI](docs/local-ai.md)。

## 選用 Docker 服務

啟動本機 API、PostgreSQL、OCI 套件庫並連接桌面應用程式：

```sh
python3 scripts/local-cloud.py --connect
```

重新啟動 XCast，或檢查**設定 → 雲服務**。指令碼保留既有金鑰和資料卷；連接服務不會啟用背景同步。同步、團隊與發布功能需要帳號，本機工具仍可免帳號使用。

營運控制台預設位址為 <http://127.0.0.1:8787/store>；修改連接埠後以實際 Compose 對應為準。建立本機示範帳號，演練發布、審核、檢舉、下架與安全控制：

```sh
python3 scripts/local-operations.py setup
python3 scripts/local-operations.py status
python3 scripts/local-operations.py rehearse
```

示範憑證儲存在本機 `secrets/local-operations.json`，請勿分享或提交。詳見[自架服務](docs/self-hosting.md)、[本機營運](docs/local-ecosystem.md)和[營運手冊](docs/ecosystem-operations.md)。公網部署還需要設定 TLS、備份及持續營運。

## 開發擴充功能

建立獨立的 XCast 擴充功能：

```sh
node scripts/create-extension.mjs my-tools
```

依照產生的說明建置 Docker 映像，再透過「Docker 擴展」連接。實用範例請見 [GitHub 儲存庫搜尋](extensions/examples/github-search/README.md)。

本機 npm 發布與安裝流程：

```sh
python3 scripts/local-npm.py
```

此指令使用本機 Verdaccio，預設位址為 `http://127.0.0.1:4873`。若需讓新擴充功能鎖定 SDK 相依套件，改用帶 `--registry http://127.0.0.1:4873` 參數的鷹架指令。SDK **尚未發布至公共 npm**。詳見 [SDK 文件](extensions/sdk/README.md)和 [Docker 執行環境與權限](docs/docker-extensions.md)。

將擴充功能程式碼視為不可信。主機操作需要宣告能力並通過授權，但 SDK 檢查不會限制擴充功能容器本身的檔案系統或網路。商店下架停止散布；簽署的安全控制可以阻止受管理的執行，但無法刪除已下載程式碼，也無法阻止在 XCast 外手動執行。離線商店擴充功能可在有效安全快照的 24 小時期間內執行。詳見[生態系安全邊界](docs/ecosystem-operations.md)。

## 資料與目前限制

- 本機資料預設位於 `~/Library/Application Support/XCast/`；開發時可透過 `XCAST_DATA_DIR` 使用獨立目錄。實驗或遷移前請備份 SQLite 資料庫。
- 帳號工作階段與加密金鑰使用 macOS Keychain。AI 服務金鑰儲存在本機設定檔中，檔案權限須為 `0600`。
- 私人同步端對端加密不涵蓋本機 SQLite、團隊分享或 AI 請求。AI 歷史使用獨立的本機加密。背景同步需主動啟用。
- 實體鍵盤/IME、真人 VoiceOver、乾淨 Mac 驗收與公證暫緩。合成效能測試與本機驗收不代表所有 Mac 的表現，也不代表完整對齊 Raycast。
- 公共 SDK 發布、外部開發者採用及持續公網營運仍是後續工作。

## 文件

| 主題 | 指南 |
| --- | --- |
| 目前範圍與路線 | [相容性](docs/compatibility.md) · [待辦事項](docs/remaining-tasks.md) · [路線圖](docs/roadmap.md) |
| 本機服務與同步 | [自架服務](docs/self-hosting.md) |
| AI 服務與工具 | [本機 AI](docs/local-ai.md) |
| 擴充功能開發 | [SDK](extensions/sdk/README.md) · [Docker 擴充功能](docs/docker-extensions.md) · [指令碼命令](docs/script-commands.md) |
| 發布與營運 | [擴充功能套件庫](docs/extension-registry.md) · [營運](docs/ecosystem-operations.md) · [本機 npm](docs/local-ecosystem.md) |
| 本機工具 | [剪貼簿](docs/clipboard-history.md) · [文字展開](docs/text-expansion.md) |
| macOS 整合 | [封裝](docs/macos-release.md) · [更新](docs/automatic-updates.md) · [輔助使用](docs/accessibility.md) |
| 驗證 | [驗收紀錄](docs/evidence/README.md) |

## 開發檢查

```sh
cargo test --workspace
cargo build --workspace
npm ci --prefix extensions/bridge
npm test --prefix extensions/bridge
npm test --prefix extensions/runtime
```

## 授權條款

[Apache-2.0](LICENSE)。第三方擴充功能與隨附相依套件保留各自的授權條款。
