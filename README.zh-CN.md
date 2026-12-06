<p align="center">
  <img src="packaging/macos/AppIcon.png" alt="XCast" width="112" height="112">
</p>

# XCast

[English](README.md) · [简体中文](README.zh-CN.md) · [繁體中文](README.zh-TW.md) · [日本語](README.ja.md)

以本地使用为先的 macOS 启动器，使用 Rust 与 GPUI 构建，可选配 Docker 服务与独立扩展 SDK。

XCast 正在持续开发。Raycast 是体验参考，目前不承诺完整对齐 Raycast 或兼容其扩展。启动器的本地功能无需账号。当前目标是在本机 Mac 使用，并通过自托管服务模拟生态运营，公网托管暂缓。

## 界面预览

以下为使用 Stitch 生成的 macOS 客户端界面设计预览（用于整体视觉概览；实际界面与文案会随本机配置和界面语言而变化）。

![XCast 主启动器 — 根搜索、计算与汇率换算及操作面板](.stitch/designs/main-launcher.png)

| 剪贴板历史 | 悬浮 AI 对话 |
| --- | --- |
| ![XCast 剪贴板历史](.stitch/designs/clipboard-history.png) | ![XCast 悬浮 AI 对话](.stitch/designs/floating-ai-chat.png) |

| 设置 — 通用 | 设置 — 扩展 |
| --- | --- |
| ![XCast 设置 - 通用](.stitch/designs/settings-general.png) | ![XCast 设置 - 扩展](.stitch/designs/settings-extensions.png) |

| 设置 — AI | 设置 — 高级 |
| --- | --- |
| ![XCast 设置 - AI](.stitch/designs/settings-ai.png) | ![XCast 设置 - 高级](.stitch/designs/settings-advanced.png) |

## Windows 与 Linux 桌面预览版

新增 `xcast-launcher` 入口，提供本地应用搜索与启动、收藏、快捷链接、片段、笔记和计算器结果，复用 macOS 的 Rust 核心、四种界面语言及明暗主题。Windows/X11 默认使用 Ctrl+Alt+Space；Wayland 全局唤起尚未实现。

```sh
cargo run --locked -p xcast-launcher
```

请在目标系统上构建此软件包，参阅[平台安装、便携包及功能边界](docs/cross-platform.md)。下方功能表描述完整的 **macOS** 客户端；预览版尚未接入 AI、同步、Docker 扩展、剪贴板历史及其他系统集成。手机和平板客户端将在 Windows/Linux 之后实施，目前尚未实现。CI 产物属于开发构建，尚未签名，也不代表实机验收通过。

## 功能

| 领域 | 当前能力 |
| --- | --- |
| 启动器 | 应用搜索、收藏、最近使用、别名、自定义快捷键、拼音与容错匹配 |
| 本地工具 | 快速链接、文本片段、剪贴板历史、文本扩展、计算器与计算历史、Spotlight 文件搜索 |
| 界面 | 原生搜索与操作面板、深浅色外观、三种窗口尺寸、四种界面语言 |
| AI | 自行配置 OpenAI Chat Completions 或 Anthropic Messages 服务；流式回答、会话、显式选择的文本附件与可选的受限工具 |
| 扩展 | 独立 `@xcast/sdk`、React List/Grid/Detail/Form 视图、Docker 运行时与宿主能力授权 |
| 可选同步 | 快速链接、文本片段、笔记、收藏与别名；主动开启的后台同步与私有同步端到端加密 |
| 本地生态 | Docker API、PostgreSQL、OCI 分发、开发者与审核员控制台、举报、安全控制和本地 npm 仓库 |

具体范围见[已验证行为与边界](docs/compatibility.md)和[待办事项](docs/remaining-tasks.md)。

## 快速开始

以下命令均在仓库根目录运行。构建需要 **macOS 14+**、`rust-toolchain.toml` 固定的 **Rust 1.99.1** 工具链、**Xcode Command Line Tools**，扩展桥接需要 **Node.js 22.15+**。只有容器扩展和自托管服务需要 Docker。

```sh
cargo run -p xcast-desktop
```

构建包含 Node、扩展桥接与原生辅助程序的本地优化应用包：

```sh
scripts/bundle-macos.sh --release --standalone
open target/release/bundle/XCast.app
```

默认使用 ad-hoc 签名，无需付费 Apple Developer 会员。应用**尚未公证**，macOS 可能要求手动允许打开。构建面向当前 CPU 架构。便携 Node 路径与生产签名说明见[打包与发布模式](docs/macos-release.md)。

### 日常使用

| 快捷键 | 操作 |
| --- | --- |
| Option + Space | 在 XCast 运行时显示或聚焦窗口，可在设置中修改 |
| ⌘K | 打开选中结果的操作面板 |
| ⌘L / ⌘S | 新建快速链接 / 文本片段 |
| ⌘E / ⌘D | 编辑 / 删除支持该操作的选中条目 |
| Return / Escape | 执行或确认 / 返回上一页 |

搜索框为空时显示收藏、建议、命令及所有已索引的应用。XCast 扫描 `/Applications`、`/System/Applications`、`/System/Library/CoreServices/Applications` 和 `~/Applications`，包括嵌套文件夹。扫描跳过应用包内部及目录符号链接；磁盘其他位置的应用不在此扫描范围内。

搜索“剪贴板历史”“文本扩展”“文件搜索”或“计算历史”即可打开本地工具。剪贴板捕获与文本扩展默认关闭，需要时再开启并授予相关 macOS 权限。

### 界面语言

在 **XCast 设置 → 通用 → 语言** 中选择 **English**、**简体中文**、**繁體中文**、**日本語** 或**跟随系统**。选择保存在本机，应用于宿主界面、内置命令与宿主授权提示。应用名称、用户内容、扩展编写的文本及原始诊断信息可能保留原语言。

四种 README 覆盖相同的配置步骤与边界。链接指向的技术指南保留现有语言。

## 配置自己的 AI 服务

本地“AI 命令”无需 XCast 账号。搜索 **AI 命令 → 打开 AI 配置**，填写 `~/Library/Application Support/XCast/ai-provider.json`：

```json
{
  "protocol": "openai",
  "base_url": "",
  "model": "",
  "api_key": ""
}
```

Chat Completions 使用 `openai`，Messages 使用 `anthropic`。`base_url` 填写 API 根路径，例如 `https://your-gateway.example/v1`；XCast 会追加 `/chat/completions` 或 `/messages`。不要把服务凭据写入 Git 或 Docker 配置。保持配置文件私有：

```sh
chmod 600 "$HOME/Library/Application Support/XCast/ai-provider.json"
```

没有默认服务或模型，启动应用或打开配置不会探测 AI 服务。只有发送提示词或主动检查模型时才会请求接口。配置的服务会接收提交的内容。文本附件必须显式选择；可选工具仅用于计算及检索已分享的附件。本机会话历史使用独立的 Keychain 密钥加密。这与团队/服务器 AI 及私有同步端到端加密相互独立。详见[配置、限制与 CLI](docs/local-ai.md)。

## 可选 Docker 服务

启动本地 API、PostgreSQL、OCI 仓库并连接桌面应用：

```sh
python3 scripts/local-cloud.py --connect
```

重启 XCast，或检查**设置 → 云服务**。脚本保留已有密钥和数据卷；连接服务不会开启后台同步。同步、团队与发布功能需要账号，本地工具仍可免账号使用。

运营控制台默认地址为 <http://127.0.0.1:8787/store>；修改端口后以实际 Compose 映射为准。创建本地演示账号，演练发布、审核、举报、下架与安全控制：

```sh
python3 scripts/local-operations.py setup
python3 scripts/local-operations.py status
python3 scripts/local-operations.py rehearse
```

演示凭据保存在本机 `secrets/local-operations.json`，不要分享或提交。详见[自托管](docs/self-hosting.md)、[本地运营](docs/local-ecosystem.md)和[运营手册](docs/ecosystem-operations.md)。公网部署还需配置 TLS、备份和持续运营。

## 开发扩展

创建独立的 XCast 扩展：

```sh
node scripts/create-extension.mjs my-tools
```

按照生成的说明构建 Docker 镜像，再通过“Docker 扩展”连接。实用示例见 [GitHub 仓库搜索](extensions/examples/github-search/README.md)。

本地 npm 发布与安装闭环：

```sh
python3 scripts/local-npm.py
```

该命令使用本地 Verdaccio，默认地址为 `http://127.0.0.1:4873`。如需新扩展锁定 SDK 依赖，改用带 `--registry http://127.0.0.1:4873` 参数的脚手架命令。SDK **尚未发布到公共 npm**。详见 [SDK 文档](extensions/sdk/README.md)和 [Docker 运行时与权限](docs/docker-extensions.md)。

将扩展代码视为不可信。宿主操作需要声明能力并通过授权，但 SDK 检查并不限制扩展容器自身的文件系统或网络。商店下架停止分发；签名安全控制可以阻止受管理的运行，但不能删除已下载代码，也不能阻止在 XCast 外手动运行。离线商店扩展可在有效安全快照的 24 小时窗口内运行。详见[生态安全边界](docs/ecosystem-operations.md)。

## 数据与当前限制

- 本地数据默认位于 `~/Library/Application Support/XCast/`；开发时可通过 `XCAST_DATA_DIR` 使用独立目录。实验或迁移前请备份 SQLite 数据库。
- 账号会话与加密密钥使用 macOS Keychain。AI 服务密钥保存在本地配置文件中，文件权限须为 `0600`。
- 私有同步端到端加密不覆盖本地 SQLite、团队分享或 AI 请求。AI 历史使用独立的本地加密。后台同步需主动开启。
- 实体键盘/IME、真人 VoiceOver、干净 Mac 验收与公证暂缓。合成性能测试与本地验收不代表所有 Mac 的表现，也不代表完整对齐 Raycast。
- 公共 SDK 发布、外部开发者采用及持续公网运营仍是后续工作。

## 文档

| 主题 | 指南 |
| --- | --- |
| 当前范围与路线 | [兼容性](docs/compatibility.md) · [待办事项](docs/remaining-tasks.md) · [路线图](docs/roadmap.md) |
| 本地服务与同步 | [自托管](docs/self-hosting.md) |
| AI 服务与工具 | [本地 AI](docs/local-ai.md) |
| 扩展开发 | [SDK](extensions/sdk/README.md) · [Docker 扩展](docs/docker-extensions.md) · [脚本命令](docs/script-commands.md) |
| 发布与运营 | [扩展仓库](docs/extension-registry.md) · [运营](docs/ecosystem-operations.md) · [本地 npm](docs/local-ecosystem.md) |
| 本地工具 | [剪贴板](docs/clipboard-history.md) · [文本扩展](docs/text-expansion.md) |
| macOS 集成 | [打包](docs/macos-release.md) · [更新](docs/automatic-updates.md) · [辅助功能](docs/accessibility.md) |
| 验证 | [验收记录](docs/evidence/README.md) |

## 开发检查

```sh
cargo test --workspace
cargo build --workspace
npm ci --prefix extensions/bridge
npm test --prefix extensions/bridge
npm test --prefix extensions/runtime
```

## 许可证

[Apache-2.0](LICENSE)。第三方扩展与捆绑依赖保留各自的许可证。
