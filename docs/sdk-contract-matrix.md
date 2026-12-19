# XCast / Raycast SDK contract matrix

审计日期：2026-12-18（历史原生实窗基线保留 2026-11-08 归档）。固定比较输入已升级至 Raycast `@raycast/api` 2.18.1
（`193/193` `AI.Model`、`563/563` `Icon`、`88/88` 顶层值导出含 `Widget`、`141/141` 嵌套运行时成员）与 `@raycast/utils` 2.3.3（`27/27`）的公开声明及实现。
这是行为与验收台账；导出名字齐全不构成完整兼容证明。

## Current authoritative status (2026-12-18 SDK 2.18.1 update; 2026-11-08 native GUI archive)

- **2026-12-18 `@raycast/api@2.18.1` Phase 1 Parity:**
  - Updated `scripts/check-raycast-exports.mjs` and `scripts/check-raycast-members.mjs` default baseline to `2.18.1` with value-bearing namespace scanning (leading-space-tolerant) and `in`-based getter presence checks (`88/88` top-level value exports including `Widget`, `141/141` nested members including all 14 `Widget.*` paths, `Color.Brown`, and `OAuth.clientIdMetadataDocument`).
  - Synced `extensions/bridge/ai-models.mjs` (`193/193`) and `extensions/bridge/constants.mjs` (`563/563` `Icon` entries with 85 newly generated public-domain/ISC Lucide SVGs in `extensions/bridge/icons/`).
  - Implemented `Widget` SDK templates, `manifest.widgets[].preferences`, `worker.mjs` `invoke_widget` entrypoint (`entryPointType: 'widget'`, `launchType: 'background'`), 12-item/120-point bounds, background interactive API guards, and actionable `showHUD` (`HUDAction` `primaryAction`/`secondaryAction`) with desktop popup action buttons, 8 s actionable HUD auto-dismiss, dismiss-on-action, and 10 s `no-view` worker grace period. Root Search widget hosting UI arrives in Phase 2.

- **2026-12-09 `@raycast/api@2.15.1` & Bridge/Host Alignment (`9f3411c..eb6e825`):**
  - Updated `scripts/check-raycast-exports.mjs` and `scripts/check-raycast-members.mjs` default declaration baseline from `2.11.1` to `2.15.1` (`190/190` `AI.Model` keys in `extensions/bridge/ai-models.mjs`, `79/79` declared top-level exports, `100/100` nested members; `@raycast/utils@2.3.3` `27/27`).
  - Fixed `extensions/bridge/worker.mjs` tool and `resourceProvider` `preferences` pass-through; added `{ macOS, Windows }` platform preference defaults (`sdk.mjs`), `"AI tool"` functionality, `{ items }` mention wrapper normalization (`tools.mjs`), command-less manifests, non-fatal `widgets` manifest tolerance (without executing widget runtime surfaces), `environment.ownerOrAuthorName` (`owner || author`), `Keyboard.Shortcut.Common` v2.0 platform pairs + `'windows'` modifier, safe non-traversal dotted entry names (`isSafeEntryName`), bounded zero-dep `ai.yaml`/`ai.yml`/`ai.json5` parsing (`ai-config-parser.mjs`), bundled `skills/<name>/SKILL.md` (`auto_inject: false`), sanitized `help.md`, TOCTOU-pinned approval-gated `ai.mcp` (never auto-started), and bounded `AI mention search` (`<= 50` items, `<= 1 MiB`, never auto-fetching URIs).
  - Hardened untrusted extension boundaries: default-deny SSRF + per-hop DNS pinning + redirect auth/cookie header stripping in `extension_http.rs`; 6-digit browser pairing (`2m` TTL, 5-attempt lockout, `0o600` SHA-256 tokens), per-extension browser consent (`browser-extension-consent.json`), and dual-layer personal + Enterprise `Blocked Websites` enforcement across Chrome extension and `browser_bridge.rs`; pure-std `127.0.0.1` Local XCast MCP server (default OFF, SHA-256 tokens, `Host` check, `Origin` rejected, read-only default allowlist, fail-closed native host confirmation for opt-in mutations) and flat-primitive MCP `elicitation/create` UI with sensitive-field warnings.
  - Retained explicit boundaries: local features stay 100% usable without an account; `manifest.widgets` runtime, unsandboxed `swift:`/`rust:` modules, and Raycast OAuth client spoofing remain intentionally unsupported; visual parity, non-UTF-8 native file operations, and production SaaS E2E retain their recorded pending scope below.

### Archived native GUI baseline (2026-11-08)

The latest [measured-alignment/USB evidence](evidence/2026-11-08-phase-b-metadata-usb/README.md)
records Markdown heading/divider, DatePicker radius and ActionPanel row/keycap
alignment, plus native empty-section and separator-placement fixes. A new
scroll-edge assertion first fails, then passes after moving top padding into the
scroll viewport; root/submenu/last-row measurements remain unchanged. Desktop
**159/159**, build/ad-hoc bundle, fmt and clippy (existing warnings) pass.
Ten serial native batches pass on the pre-scroll-edge bundle; the final bundle
then passes the focused panel comparison, full ActionPanel and real system
Pinyin suites. This is a debug development bundle, not distribution signing.
The synthetic wheel helper now lives 100ms after asynchronous HID posting;
48/48 first-event trials passed before the final padding-only change, and the
full ActionPanel wheel check passes afterward. This is a tested mitigation,
not an established macOS root cause or physical-trackpad guarantee.

The mounted `/Volumes/test` is Journaled HFS+: valid-name operations pass, but
invalid filename bytes become ASCII percent sequences in actual directory
entries. It cannot validate real non-UTF-8 native operations; no disk or
permission change was made. The connected REA server is Linux/arm64 and cannot
access the Mac target or perform native macOS observation; no REA rendering
conclusion is claimed. Full material/font/spacing/footer and all-combination
visual parity remain open. Prior cross-Space/shared-Space geometry acceptance
retains its recorded scope. Per the user's 2026-11-08 instruction, unfinished
Phase B work is [deferred, not completed](phase-b-deferred-2026-11-08.md).
Phase B3 (Extension Store) includes S1's wrapper-manifest schema and signed-index
verifier, plus a [native Mac Store interface](evidence/2026-11-08-store-mac-ui/README.md)
prioritized by the user ahead of registry work. “Browse Extension Store” opens a
searchable, read-only list of locally registered packages and their details;
the online catalog and installation are explicitly unavailable. This reuses the
native list/detail host; it does not complete S5's search/install acceptance.
Registry, publishing and install/update/remove remain unimplemented; Phase C/D
and GitHub Actions remain unstarted. Delivery continues through local commits only.

Earlier increments retain their original scope:

Previous [Phase B material/MenuBarExtra evidence](evidence/2026-11-08-phase-b-material/README.md)
records a blurred native backing with translucent extension surfaces, tighter
18pt keycaps, and a Metadata divider that continues below the scroll body.
MenuBarExtra sections, images, disabled root/submenu items, Cmd-Shift-J, nested
callbacks and primary/alternate tooltip OCR pass in the actual AppKit menu.
Visual-comparison and menu captures allowlist owned windows and synthetic backdrops;
filtered material appearance is not live-material proof. A separate guarded
external-display probe passes dark/light/dark response (28.80/59.22/28.80),
without claiming blur-kernel equivalence. The final bundle passes desktop
158/158 and eight serial native suites. Menu tracking failures and one second-
push failure before two unchanged navigation passes remain archived and unresolved.
Complete visual parity and real non-UTF-8 native file operations remain open.
Shared-Space geometry
retains its prior scoped acceptance; no Store/C/D or Actions work has begun.

最新 [解锁后最终 bundle 验收](evidence/2026-11-08-phase-b-unlocked/README.md)覆盖上一轮锁屏 pending：底栏主动作改半粗白字与 6pt 间距；实测发现 Detail 缺返回按钮，现复用已有返回处理及 Form 的 45pt 无搜索页头，并保留隐藏输入焦点。desktop **158/158**、build/bundle、fmt、clippy（既有警告）通过。最终 bundle 串行 visual、navigation、完整 ActionPanel、真实系统拼音、组件切换/加载/回调均通过；Detail 的 Cmd-K、实际返回点击/onPop 和 Cmd-B 已验证。九个视觉状态、七组已检查参考并排图及固定 List/Grid 像素抽样通过；完整视觉 parity 仍开放。

最新 [共享 Space 验收](evidence/2026-11-07-phase-b-shared-spaces/README.md)：用户关闭独立 Space 后，AppKit 实际设置为 false；`(-400,100) 600×300` 横跨矩形的 SDK/独立 AX 几何及恢复通过，普通双屏移动保持共享 desktopId 通过。本轮只改验收脚本，重编译 Swift 并通过 Python 语法和两项原生验收，未重跑 desktop/bridge/workspace。下面旧横跨失败记录仅适用于独立 Space 开启时；任意矩形、完整视觉和真实非 UTF-8 原生文件操作仍待验收。

最新证据见 [Metadata/动作对齐归档](evidence/2026-11-06-phase-b-action-metadata/README.md)及 [bounds/byte-path 归档](evidence/2026-11-06-phase-b-bounds-byte-paths/README.md)：desktop **158/158**。Metadata 行/标签/链接及窄列表附件裁剪、动作默认 keycap/搜索/子菜单进一步对齐；快捷键走共享提交路径且不污染动作选择。ActionPanel 独立递增计数、Metadata、日期文本/日历与 PickDate 自定义/默认快捷键、真实拼音和宿主 Account 请求正文回归通过。八个视觉状态/七组并排图只证明已渲染状态，不等于像素 parity。跨 Space 与普通双显示器矩形保留前轮通过证据；已测横跨矩形受 AppKit 重定位限制，明确拒绝并恢复。真实 `ff` 文件名仅 macOS list/stat、SDK 字节剪贴板通过，原生读/创建/改名 EINVAL、unlink 无实际删除、Trash 拒绝。完整视觉 parity、任意横跨矩形和真实字节路径原生操作仍开放；仅本地提交，Store/C/D、Actions 未启动。

前轮 Metadata 布局证据见 [双栏详情归档](evidence/2026-11-06-metadata-layout/README.md)：`List.isShowingDetail` 的选中详情移到右栏并独立滚动；标题与值分列，值/标签右对齐。显式和自动 ID 的四个长详情切换、空详情、tooltip/标签/根与空视图回调、受控 List/Grid 和独立 Detail 导航实窗通过；desktop 153 项通过。此结果修正此前的上下堆叠布局，不构成完整视觉 parity。

## 核心公共 API 与宿主

| 范围 | 已实现行为 | 验收与边界 |
| --- | --- | --- |
| Clipboard / Paste actions | 文本、数字、HTML、文件、concealed/transient、历史 offset；宿主向先前应用粘贴与恢复窗口 | 真实窗口粘贴已通过；需要 macOS Accessibility |
| AI | ask 流式事件、abort、模型 provider、refreshModels、experimental_decide、`AI.Model` 2.15.1 (`190/190`)、`"AI tool"`、受限 `AI mention search` (`<=50` 项，不自动抓取 URI)；本地/BYOK/CLI 或自有 SaaS 服务 | 本地流式窗口与桥接/宿主单测已通过；SaaS 隔离端到端验收单独记录；实际模型由 provider 提供 |
| OAuth / OAuthService | PKCE、state 单次消费、扩展包名绑定、Keychain、refresh、provider presets | 本地回调及刷新通过；使用 XCast 自有 client/redirect/relay，第三方生产 consent 和部署不由本地测试证明 |
| Toast / HUD / Alert | 可更新原生浮层、操作按钮、确认与取消、记住选择、破坏性操作、图标 | 有桥接和原生窗口证据；多显示器布局/同时多通知不宣称与 Raycast 像素相同 |
| Storage / Cache | extension-scoped storage、namespace、LRU、TTL、订阅、持久化与损坏缓存回退 | bridge/host 测试；不复用 Raycast 数据库格式 |
| Window / Search / navigation | closeMainWindow、clearSearchBar、popToRoot、持久化默认窗口行为、React push/pop callbacks；受控 `searchText`、`selectedItemId`、用户输入协调及组件替换 selection 已进入实时协议 | 协议/桥接测试已覆盖；没有把每种组件替换和跨窗口原生视觉行为宣称为完整 GUI 验收 |
| Files / Apps / Quick Look | PathLike 统一、open、trash、Finder、默认/前台应用、Quick Look 会话内切换/替换/清理、受控 FilePicker 读取授权 | FilePicker 和 Quick Look 已实窗通过；非 UTF-8 路径以 base64 无损传输，原生 URL 保留字节；[真实字节文件探测](evidence/2026-11-06-phase-b-bounds-byte-paths/README.md)仅 list/stat、SDK 剪贴板通过，原生读/写/改名/删除/Trash 未通过；私有 pasteboard flavor 不保证原生打开，系统权限由当前设备决定 |
| BrowserExtension | 6 位一次性配对码（2 分钟过期、5 次锁定、`0o600` SHA-256 客户端令牌）、逐扩展浏览器访问授权 (`browser-extension-consent.json`)、个人与企业 `Blocked Websites` 双层拦截；browser/native messaging 内容及标签页读取 | 已有浏览器扩展/native-host 与宿主单测及浏览器验收；需用户安装并配对浏览器扩展；被屏蔽网站绝不暴露给扩展或 AI `@tab` |
| WindowManagement | 当前窗口/bounds、opaque Space ID、枚举/归属、同 Space/跨 Space 移动、全屏 | [原生证据](evidence/2026-11-06-phase-b-native-polish/README.md)：活动/非活动目标、独立目标视觉和恢复、真实双显示器通过；[bounds 验证](evidence/2026-11-06-phase-b-bounds-byte-paths/README.md)要求请求字段稳定回读，失败验证恢复；横跨在独立 Space 开启时明确拒绝并恢复；[关闭时的指定矩形通过](evidence/2026-11-07-phase-b-shared-spaces/README.md)。AX 授权及目标校验保留；私有移动 ABI 仅在 macOS 27.2 验证，超时可晚到，桌面+尺寸并非原子操作 |
| launchCommand / metadata / deeplink | host 路由、launch props、generation、metadata、命令和工具入口 | 不复用 Raycast 私有 Store 身份或 URL 所有权 |
| preferences / environment / diagnostics | manifest defaults（含 `{ macOS, Windows }` 平台默认值）、命令与 tool/resourceProvider 偏好透传、Keychain 密码、`ownerOrAuthorName` (`owner \|\| author`)、`Keyboard.Shortcut.Common` v2.0 平台快捷键与 `'windows'` 修饰键、capability flags、诊断持久化及 Developer Tools | canAccess 是宿主能力标识，不能代替 macOS 授权结果；诊断/工具窗口已验收 |

## React 组件与 props

| 范围 | 当前实现 | 待确认行为 |
| --- | --- | --- |
| List / Grid | hooks/context 自定义 slot、root/empty/item actions、过滤/分页、selection/search callbacks、受控 props、itemSize、section layout；受控搜索/选中项实时更新与安全 clamp | 桥接/宿主协议已覆盖；[最新实窗](evidence/2026-11-06-grid-layout/README.md) 验证八列、root/section 宽高比、标签/附件在内容下方、可见省略号和跨组键盘滚动；全部原生视觉组合仍不宣称完全等价 |
| Item / EmptyView | title/subtitle tooltips、图标/fallback/mask/tint、accessories icon/text/tag/date/tooltip/color、empty icon、detail、quickLook | title/subtitle、EmptyView 图标及 Metadata accessories 已实窗通过；本轮窄详情列表保留前导附件并裁剪尾部，tooltip 回归通过；完整 typography、hit-target 和视觉组合仍不宣称像素 parity |
| Detail / Metadata | Markdown、图片、Label icon/colored text、Link target、Tag icon/color/onAction、separator；支持自定义 React children；List 选中详情位于右栏并独立滚动，Metadata 标题/值分列 | [最新实窗证据](evidence/2026-11-06-phase-b-action-metadata/README.md)及[双栏实窗证据](evidence/2026-11-06-metadata-layout/README.md)：显式/自动 ID 长详情切换和滚动、空详情、accessories tooltip、TagList/root/empty 回调通过；完整 typography、hit-target 和组合视觉仍不宣称像素 parity |
| Form | 字段 ref focus/reset、非键盘 focus/blur、draft/storeValue 重启持久化、submit 成功清草稿/失败保留、Markdown textarea；可搜索 Dropdown/TagPicker | bridge/host popup 协议和专项测试已覆盖；Date/DateTime 与直接 `Action.PickDate` cancel/accept 已通过；完整视觉 parity 仍 pending |
| Dropdown slots | 自定义 React 组件选项、图标/fallback/mask/tint/keywords、throttle；搜索和选中回传 | 可搜索弹窗协议已实现并测试；不宣称与 Raycast 原生弹窗像素级相同 |
| Action / ActionPanel | 子菜单、autoFocus、破坏性颜色、copy/paste/open/push/submit/quicklook/date 等宿主动作；onOpen/onCopy/onPaste/onPush/onPop | [最新动作回归](evidence/2026-11-06-phase-b-action-metadata/action-panel/result.json)，历史见[紧凑弹层归档](evidence/2026-11-06-action-panel-layout/README.md)及[独立搜索归档](evidence/2026-11-06-action-panel-search/README.md)：默认快捷键规则有 List/Grid/Detail/Form 四类单元测试；List/Form 前两项默认快捷键、无快照次动作之后的主动作计数、共享原生/宿主提交路径、右下覆盖、子菜单、滚轮/键盘、分组/长标题、快捷键、动态 override，以及过滤后原始动作索引、空结果、List 查询/Form 草稿保留和焦点恢复实窗通过；完整视觉 parity 仍 pending |
| MenuBarExtra | 原生 status item、template icon、动态 loading/title/tooltip、section/submenu、item callback；各会话独立图标目录与异步刷新、alternate 图标 | [最新持久证据](evidence/2026-11-06-phase-b-native-polish/menu-bar/result.json)：primary/alternate tooltip OCR、原生属性、title/loading、Option 选择及回调通过；初始/替换图标 `NSImage.isTemplate=true`；完整视觉 parity 仍 pending |
| Image / Icon / Color | theme sources、mask/fallback/tint、远程受限加载、FileIcon 系统提取；公开 enum 值 | FileIcon 已有 bridge/host 测试和无效路径 fallback；仍不自动等同于实窗像素验收或跨平台图标完全一致 |

组件通过受控 React render tree 和宿主协议实现。组件函数在 renderer 中不产生 DOM
不等于动作或 slot 缺失；判断依据是回调注册、快照及实际宿主副作用。

## Hooks 与工具包

| 范围 | 当前实现与证据 |
| --- | --- |
| useNavigation / useActionPanel / IDs | React session/context、push/pop callbacks、菜单上下文、稳定 React ID |
| useCachedState / useLocalStorage | extension-scoped cache/storage、Date/Buffer/undefined 编码、损坏缓存回退、乐观更新/失败回滚 |
| useForm | values/itemProps/validation/handleSubmit/reset/focus、imperative ref、同步状态引用；无参 reset 不直接替换 hook state，仅 truthy 显式 values 替换；缺失字段仍 reset ref，其 onChange 可更新 state；多字段 reset 串行执行；已有桥接和部分原生表单验收 |
| usePromise / useCachedPromise / useFetch | lifecycle callbacks、abort、mutate、分页累计/动态 pageSize/onData、`usePromise` 默认 terminal page size=50（`Stream` 默认 20）、非分页 pagination undefined、缓存及 revalidate |
| useAI / frecency / failure toast | streaming/abort、execute:false 时 revalidate 不发请求、decay/排序、错误描述/log copy/自定义 callback；AI.Model 包含 2.15.1 全量 190 项，实际模型由 provider 提供 |
| process / AppleScript / PowerShell | host-mediated 运行、流/取消/超时；PowerShell 平台限定；process 原生窗口已验收 |
| SQL / StreamJSON | 受限只读数据库、hook lifecycle、增量 JSON 解析/过滤/取消；已有独立及原生验收 |
| OAuth helpers / icon / deeplink / cached functions | 公开参数行为通过专项测试；生产 provider/identity 保留上述外部边界 |
| useUnstableAI | 官方声明返回 undefined；当前实现符合该合同，不是功能缺口 |

## Manifest、Tools、权限与 SaaS

- Manifest 支持本地扩展与无命令扩展（仅声明 `tools`、`resourceProvider` 或 `ai`）、安全非遍历含点名称 (`isSafeEntryName`)、非致命容忍 `widgets`（不执行 widget 运行时）、`ai.yaml`/`ai.yml`/`ai.json5`、内置 `skills/<name>/SKILL.md`（始终 `auto_inject: false`）、净化 `help.md` 与 TOCTOU 指纹审批门控 `ai.mcp`（绝不自动启动）；不要求测试 fixture 具有 Store 发布身份。
- Tools 采用官方 name/title/description/icon/functionalities（含 `"AI tool"` 与 `"AI mention search"`）及 tool 级 `preferences` 透传，resourceProvider 为顶层字符串入口；确认图片、mention（支持数组及 `{ items }` 包装，`<=50` 项且不自动抓取 URI）、resource 输出按公开合同处理。Developer Tools 真实窗口已通过确认拒绝/批准、JSON 输入、工具与资源输出、Esc 返回。
- 扩展进程是不可信进程（非完整 OS 沙箱），npm 依赖以 `--ignore-scripts` 安装，文件访问受 Node permission 与授权路径约束；扩展 HTTP 在 `extension_http.rs` 默认拒绝私有/回环/链路本地/元数据地址并逐跳固定 DNS 与剥离重定向 `Authorization`/`Cookie`/`Proxy-Authorization`；网络、进程、浏览器访问、原生对话框、Keychain 等均通过宿主能力门控调用；不能把组件支持描述成任意宿主权限。
- 本地 XCast MCP 服务器默认关闭，仅监听 `127.0.0.1`、校验 `Host` 头与以 SHA-256 哈希存储的 256-bit 每客户端 Bearer 令牌并拒绝所有 `Origin` 头（零 CORS），默认只开放只读工具/资源；写入类工具默认关闭且每次必须经宿主原生确认（fail-closed）；永久禁止暴露 Keychain、API Key、OAuth、剪贴板、Shell 或任意文件系统。外部 MCP 服务器的 `elicitation/create` 仅支持扁平基础字段并附带不可信来源与敏感字段警告。
- 自有 SaaS 注册/邮箱验证/登录/密码重置/旧会话撤销/团队接口已通过隔离真实 PostgreSQL/邮件 stub 端到端测试。
- Stripe checkout 并发幂等、签名 webhook 去重/过期事件/异步未支付 entitlement 已通过隔离服务；生产支付尚未执行。
- SaaS Account/Teams/Billing/AI 的协议、host action 路由和隔离服务测试及 focused native flow 已通过；all-surfaces run 使用隔离 test data/Keychain 与 loopback stub，生产 OAuth/Stripe/AI 与完整生产 E2E 仍未验收。本地功能无需账号。
- Raycast 签名 Store、私有团队分发和 Raycast 计费身份不是 XCast 自有服务的兼容承诺；生产邮件、OAuth relay、Stripe、AI provider 的部署需环境验收。

## 原生验收证据

| 场景 | 最近通过的证据或待修复记录 |
| --- | --- |
| title/subtitle tooltip、EmptyView icon | `presentation-window.py`；`/tmp/xcast-presentation-window3.log`；`/private/tmp/xcast-presentation-window-_02jtx6q` |
| Developer Tools | `/tmp/xcast-tool-info-native5.log`；`/private/tmp/xcast-developer-tools-rszpgsmh`；undefined info 整项隐藏、显式空值保留、拒绝/批准、Tool/resource 输出与 Esc 返回通过 |
| MenuBarExtra title/loading/callback/images | [最终 bundle 结果](evidence/2026-11-06-phase-b-native-polish/menu-bar/result.json)及[原生观察](evidence/2026-11-06-phase-b-native-polish/menu-bar/native-status-images.jsonl)：primary/alternate tooltip OCR、实际属性、图标、title/loading、Option 回调通过；初始/替换模板图标 18×18→12×18；AX 点坐标按截图缩放校准；个人桌面截图不归档；完整视觉 parity 仍 pending |
| useForm 多字段 reset | `/tmp/xcast-form-reset-native1.log`；`/private/tmp/xcast-form-reset-window-2w8mgly9`；真实键盘修改两字段后 Action 无参 reset 恢复 Alpha/Beta、活动输入框同步、错误清除；LocalStorage/OCR 和前后截图人工检查通过；桥接另覆盖 reset 后关闭、导航及同层页面替换隔离 |
| 受控 List/Grid | [最终 bundle 结果](evidence/2026-11-06-phase-b-native-polish/controlled-list-grid/result.json)；搜索、selection、受控 props、回调和 Grid itemSize 原生回归通过；不宣称像素 parity |
| Small Grid 长标题/副标题 | [最终 bundle 结果](evidence/2026-11-06-phase-b-native-polish/grid-small-labels/result.json)：八列标题/字幕在内容框下方，单行省略号和附件通过；3:2 root、16:9/3:4 section 及跨组键盘选择通过；高 tile 下方标签需滚轮检查；不宣称完整 parity。历史 tooltip 证据见[前轮 Grid 归档](evidence/2026-11-06-grid-layout/README.md) |
| List/Grid/Detail/Form loading 与回调 | [最终 bundle 结果](evidence/2026-11-06-phase-b-native-polish/components-loading/result.json)；组件切换、React loading、三个 action callbacks 和 LocalStorage 状态原生通过；大 Grid 分别滚动检查头部/动作行；不宣称完整视觉 parity |
| Searchable Dropdown/TagPicker | `/tmp/xcast-searchable-dropdown5.log`；`/private/tmp/xcast-searchable-dropdown-3nhcc9up`；Form.Dropdown、Form.TagPicker、List.Dropdown 搜索过滤与回调原生通过；不宣称像素 parity |
| Navigation callbacks | `/tmp/xcast-navigation-callback6.log`；`/private/tmp/xcast-navigation-callback-0d291hmq`；Action.Push、onPush、useNavigation.pop、onPop 原生通过 |
| Metadata native resume | `/tmp/xcast-metadata-resume.log`；`/private/tmp/xcast-metadata-accessories-jbmjlc8h`；accessories、TagList callback、root/empty callback、ActionPanel screenshot 通过；不代表完整像素 parity |
| Metadata 双栏详情 | [最终 bundle 结果](evidence/2026-11-06-phase-b-native-polish/metadata/result.json)；四个长详情（含自动 ID）从顶部切换并各自滚到底部，左栏不变；空详情清空右栏；tooltip、标签/根/空视图回调和导航回归通过；历史见[布局归档](evidence/2026-11-06-metadata-layout/README.md) |
| Metadata ImageLike / 混合 Tag | `/tmp/xcast-metadata-fallback-native1.log`；`/private/tmp/xcast-metadata-accessories-5b5jpodh`；备用图像与 tint、circle/roundedRectangle 截图人工检查通过；PLAIN 不触发相邻回调、CLICK TAG 正常触发；不代表全部 ImageLike 组合或像素 parity |
| SaaS Teams native resume | `/tmp/xcast-saas-teams-resume.log`；`/private/tmp/xcast-saas-ui-sm5ug4vm`；创建团队、添加成员、修改 admin、删除成员通过；更完整 Account/Teams/Billing/AI all-surfaces 证据见下行 |
| SaaS AI native resume | `/tmp/xcast-saas-ai-resume4.log`；`/private/tmp/xcast-saas-ui-xg2owbmd`；textarea 输入、Cmd+Return、team AI SSE 请求及 native reply 通过；仅 loopback stub，生产 credentials/provider parity 仍 pending |
| SaaS all-surfaces native resume | `/tmp/xcast-saas-all-resume2.log`；`/private/tmp/xcast-saas-ui-i7rlbi9u`；Account 登录/注册/忘密/验证/重置、Teams CRUD、Billing checkout/portal、AI prompt 流式回复通过；隔离 test data/Keychain + loopback stub，生产服务仍 pending |
| Date / DateTime / PickDate | [最终 bundle 日志](evidence/2026-11-06-phase-b-native-polish/xcast-b-final-date-picker-window.log)；min bound、原生日历选择并保留文本输入、DateTime cancel/accept 与日历保留时间、直接 Action.PickDate cancel/accept 通过；完整 DatePicker 视觉 parity 仍 pending |
| FilePicker | [选定路径读取证据](evidence/2026-11-06-phase-b/file-picker-native.log)；空格、百分号和井号路径、Promise/callback、隐藏文件通过；未选相邻文件和伪造授权被拒绝 |
| Clipboard file paths | [剪贴板原生证据](evidence/2026-11-06-phase-b/clipboard-file-native.log)；string、Buffer、file URL 输入，Unicode/空格/百分号/井号路径往返通过；测试恢复全部原剪贴板类型 |
| Clipboard paste | `/tmp/xcast-clipboard-paste-window7.log` |
| Stream JSON | `/tmp/xcast-stream-json-window2.log` |
| Quicklink metadata | `/tmp/xcast-quicklink-metadata3.log` |
| Quick Look | `/tmp/xcast-quick-look-native2.log`；`/private/tmp/xcast-quick-look-window-605a1uj8`；历史运行；本轮持久归档 `quick-look-native.log` 补充宿主 SIGKILL 清理及独立预览不受影响的实窗证据 |
| ImageLike tooltips | [最新 Grid 归档](evidence/2026-11-06-grid-layout/README.md)：List icon、legacy List accessoryIcon、Grid content/accessory icon 原生 hover/OCR 通过；复查纠正 List 附件位置变化后重建验收 |
| MCP install / management | `/tmp/xcast-mcp-final3.log`；`/private/tmp/xcast-mcp-servers-window-m_czfht3`；取消、确认、安装、CLI export/remove、重装及启动器 list/export/remove 通过；仅保存配置，不执行服务或工具 |
| Window bounds / fullscreen | [同 Space](evidence/2026-11-06-phase-b-continuation/window-same-space.log)、[全屏](evidence/2026-11-06-phase-b-continuation/window-fullscreen.log)；无效 desktop 拒绝后 AXFullScreen 仍为 true |
| Cross-Space / multi-display / IME | [最新原生归档](evidence/2026-11-06-phase-b-native-polish/README.md)；活动外屏 Space、同屏非活动 Space 独立视觉与恢复、两种缩放/负原点双屏、三个文本表面的真实拼音通过；旧失败保留为历史 |
| List item / Grid root Cmd+G | [真实快捷键验收](evidence/2026-11-06-phase-b-continuation/cmd-g.log)、[计数](evidence/2026-11-06-phase-b-continuation/cmd-g-result.json)；观察区间内依次为 1、2，无重复 |
| Official visual comparison | [样例及截图](evidence/2026-11-06-phase-b-continuation/README.md#official-raycast-comparison)；当时 Metadata 为上下堆叠，现已改为双栏；Grid 布局亦已修正，本轮复用相同 fixture 和留存官方参考，新增最终 bundle 的八个状态及并排比较；材质、字体、keycap 和部分图标间距仍有差异，未宣称 parity。Date 官方样例为表达式下拉，原生日历为用户选择的产品差异 |

前轮完整回归：bridge 250/250、parser 4/4、Rust workspace 180/180（core 24 + desktop 152 + server 4），fmt、clippy、导出名字 79 项及嵌套成员 100 项检查、ad-hoc 开发 bundle 通过，见 [前轮归档](evidence/2026-11-06-phase-b/README.md)。最新本轮通过 desktop build、158 项 desktop 测试、fmt、clippy（既有警告）、ad-hoc bundle、Python/Node 语法检查和上述实窗回归；原生几何四项及 bounds 六项自检通过。未重跑 bridge/parser/workspace 全套；不等于发行签名或完整兼容。

最新 [bounds/byte-path 归档](evidence/2026-11-06-phase-b-bounds-byte-paths/README.md)
补充最终 bundle 的日期文本/日历、无效与超范围草稿保留及零回调、动作保护、Form reset、
真实拼音、x-only/width-only 与双屏独立 AX 回读。无效日期会阻止所有动作（包括自定义 reset），
仍可直接改文本或使用 Calendar；Option+Return 打开日历。AX 成功后现在须验证请求字段，
失败恢复原几何并明确报告；真实横跨矩形结果为 unsupported-rectangle-restored，不能算横跨通过。
真实 `ff` 文件名字节在 OrbStack 挂载可列出/stat，Linux 读/改名/删除通过；macOS
读/创建/改名 EINVAL，unlink 无实际效果，SDK Trash 失败。SDK Buffer 剪贴板字节往返
及普通 Unicode/空格/%/# 路径通过，私有 file-URL flavor 仅保护 SDK 字节读取，不能保证原生打开。
八个视觉状态和七组并排图仍可见材质、字体、间距及 footer 差异。Desktop 157/157、bundle、
fmt、clippy（既有警告）、语法、geometry/bounds 4/12 自检通过；未重跑全套 bridge/parser/workspace。

明确保持 pending 的边界：Metadata 的完整原生 typography/hit-target/组合视觉、MenuBarExtra
完整视觉 parity、SaaS 生产 OAuth/Stripe/AI 服务与完整生产 E2E、DatePicker
及 ActionPanel、List/Grid 的完整视觉 parity，以及跨屏横跨边界的任意窗口矩形和真实非 UTF-8 文件操作验证。跨 Space/物理双屏/真实拼音的上述限定范围已通过。协议或专项测试通过不等于这些
原生验收已完成。
