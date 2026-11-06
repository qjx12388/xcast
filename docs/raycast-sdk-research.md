# Raycast SDK 官方兼容研究

更新时间：2026-11-05。资料只采用 Raycast 官方开发者文档的 Markdown 页面；文档索引为 [`llms.txt`](https://developers.raycast.com/llms.txt)。本文记录 XCast 兼容清单中仍需要优先处理的行为，不把“有一个同名函数”当作兼容完成。

当前实现状态以 `docs/compatibility.md` 和 `docs/sdk-gap-audit-2026-11-05.md`
的 authoritative status 为准；最新根验证为 bridge 238/238、parser 4/4，
并已完成 ActionPanel、DatePicker 直接操作和 List/Grid 图标 tooltip 的专项
实窗验收。本文后续段落保留研究过程与历史缺口，不覆盖该状态摘要。

## Detail 与 Markdown 图片

官方 [`Detail`](https://developers.raycast.com/api-reference/user-interface/detail.md) 定义 `markdown` 为 CommonMark 字符串，并明确给出 `![Image Title](example.png)` 的扩展 assets 图片示例。官方还定义了两个 Raycast 扩展参数：`raycast-width` 和 `raycast-height` 用于自定义图片尺寸，例如 `example.png?raycast-width=250&raycast-height=250`；`raycast-tint-color` 用于给 Markdown 图片着色。XCast 已接入图片节点和尺寸参数，图片标题目前仅在加载失败时作为替代文本显示；当前支持不透明 CSS 命名色、RGB、十六进制和 `raycast-*` 语义色 tint。独立 tint alpha 尚未支持。

上述缺口中，XCast 现已在独立真实窗口显示 assets 图片，并应用 `raycast-width` / `raycast-height`；语义色已支持。行内粗体、斜体、代码、删除线及表格也已在真实 Detail 窗口验收（`/tmp/xcast-markdown-table-window.png`）。CSS 命名色 tint 已在真实窗口显示紫色 `rebeccapurple` 勾号（`/tmp/xcast-named-tint-window.png`）；表格单元格内的行内格式、精确链接点击区域和完整 CommonMark 布局仍未实现。图片验收图：`/tmp/xcast-markdown-image-window.png`。

来源：<https://developers.raycast.com/api-reference/user-interface/detail.md>

## Browser Extension

官方 [`Browser Extension`](https://developers.raycast.com/api-reference/browser-extension.md) 暴露 `BrowserExtension.getContent(options)` 和 `getTabs()`。`getContent` 支持 `html`（`document.documentElement.outerHTML`）、`text`（`document.body.innerText`）和启发式 `markdown` 三种格式，可用 `cssSelector` 限定首个匹配元素，也可指定 `tabId`；`getTabs` 返回 tab 的 `id`、`url`、`active`，以及可能未定义的 `title`、`favicon`。XCast 已通过 Chrome 扩展与 Native Messaging 桥实现首版，并在隔离 macOS 真实窗口读到测试页的 tab、HTML、文本与 Markdown（`/tmp/xcast-browser-accepted.png`）。仍缺其他浏览器、精确 reader mode 转换、普通安装流程验收与每扩展权限控制。宿主的普通 `open()` 调用不能替代这些能力。

来源：<https://developers.raycast.com/api-reference/browser-extension.md>

## 窗口、搜索栏和窗口管理

官方 [`Raycast Window & Search Bar`](https://developers.raycast.com/api-reference/window-and-search-bar.md) 要求 `clearSearchBar({ forceScrollToTop? })`、`closeMainWindow({ clearRootSearch?, popToRootType? })` 和 `popToRoot({ clearSearchBar? })`。`PopToRootType` 有 `Default`（遵循用户偏好）、`Immediate` 和 `Suspended` 三种语义。XCast 已实现部分清空、关闭和立即返回路径，但兼容清单仍标记用户可配置的“Pop to Root Search”偏好及完整生命周期为缺口。

官方 [`Window Management`](https://developers.raycast.com/api-reference/window-management.md) 定义 `getActiveWindow()`、`getWindowsOnActiveDesktop()`、`getDesktops()` 和 `setWindowBounds()`，以及窗口的 `id`、`bounds`、`desktopId`、`application`、`resizable`、`positionable` 和 `fullScreenSettable` 字段。`environment.canAccess(WindowManagement)` 用于预检。XCast 已接入 macOS 当前可见窗口的读取、位置与尺寸修改和通过 Accessibility 进入全屏；`getDesktops()` 现在通过可用的 macOS Space API 返回 opaque `space:<id>` 条目，并支持桌面-only 移动，缺少私有符号时回退到屏幕级行为。跨 Space 的真实视觉验收仍未完成。

## 图标和图片类型

官方 [`Icons & Images`](https://developers.raycast.com/api-reference/user-interface/icons-and-images.md) 将 `Image.ImageLike` 作为多个组件的统一输入，并提供完整的 Icon 枚举以及图片来源、fallback、mask 等类型契约。XCast 已覆盖部分图标枚举、局部文件/HTTPS/data 图片和 fallback，但尚未证明完整枚举、所有组件的 tint/mask 和 ImageLike 组合行为与官方一致。

## `@raycast/utils` hooks 与工具 API（独立包）

本节的 hooks 与工具函数属于 `@raycast/utils`，不是 `@raycast/api` SDK 的组成部分，应作为单独的兼容项目。XCast 已接入包加载入口、`useCachedState` 的基础持久化和进程内同步、`useLocalStorage` 的异步 JSON 存储、`useForm` 的校验/ref/重置，以及 `usePromise` 的异步状态、取消、分页和乐观更新。`useCachedState` 和 `useCachedPromise` 已实现 `cacheWriteDebounce`，进程内同步先于磁盘写入；key/namespace 切换及最终卸载会处理待写入值。`useCachedPromise` 的类型化身份包含命令、调用位置、函数与参数，支持持久化分页/乐观值、自定义或关闭回滚以及失败时保留旧缓存；仍不承诺与 Raycast 私有缓存算法逐字节一致。宿主正常退出 worker 前提供最多一秒的关闭/卸载窗口，崩溃或强制终止不能保证尚未落盘值。

本批实现 `useAI` 的增量文本、加载/错误状态、`execute`/`stream`、手动重试、最新生命周期回调及过期/卸载结果抑制；`useFrecencySorting` 支持十天半衰期、访问权重、重置、namespace、自定义 key 与未访问项排序，并持久化到本地 Cache。七项真实 macOS 窗口验收覆盖流式中间态、最终文本、访问排序、进程重启后恢复排序、重置、提供商失败和点击 Retry 后恢复（`/private/tmp/xcast-utils-window-zzq6e7q6`）。AI 取消仍只在 worker 抑制结果，不能取消宿主 HTTP 请求；缓存可被淘汰，也没有跨进程实时同步。

官方文档索引列出以下独立 API，不能由当前 `useId` 或基础状态更新替代：[`useCachedState`](https://developers.raycast.com/utilities/react-hooks/usecachedstate.md)、[`usePromise`](https://developers.raycast.com/utilities/react-hooks/usepromise.md)、[`useCachedPromise`](https://developers.raycast.com/utilities/react-hooks/usecachedpromise.md)、[`useFetch`](https://developers.raycast.com/utilities/react-hooks/usefetch.md)、[`useForm`](https://developers.raycast.com/utilities/react-hooks/useform.md)、[`useExec`](https://developers.raycast.com/utilities/react-hooks/useexec.md)、[`useSQL`](https://developers.raycast.com/utilities/react-hooks/usesql.md)、[`useAI`](https://developers.raycast.com/utilities/react-hooks/useai.md)、[`useFrecencySorting`](https://developers.raycast.com/utilities/react-hooks/usefrecencysorting.md)、[`useStreamJSON`](https://developers.raycast.com/utilities/react-hooks/usestreamjson.md) 和 [`useLocalStorage`](https://developers.raycast.com/utilities/react-hooks/uselocalstorage.md)。XCast 已接入上述 hook；`useExec` 和 `useStreamJSON` 分别委托受控宿主进程与增量 JSON 解析器。已接入 hook 的精确缓存身份、取消、分页与回调语义仍须按各自兼容记录判断。

`useFetch` 已通过宿主 HTTP transport 支持 JSON/text、自定义 Response parser、请求方法/headers/body、cursor/lastItem 分页、第一页持久化、mutation 回滚、重试与过期结果抑制，并完成真实窗口验收。Node 直接联网仍被禁止；此 transport 不替换 global fetch，也未适配任意 Node 网络客户端。当前不支持 Blob/FormData/流式请求体及 Request 自带 body，响应会先缓冲；取消不能即时中断已阻塞的宿主 I/O。宿主允许显式 HTTP(S)，包括 loopback/private 地址，尚无每扩展 network grant 或域名 allowlist。

`executeSQL` / `useSQL` 已接入宿主 SQLite 只读查询、类型化 JSON 行、执行开关、回调、刷新和乐观更新回滚。首次读取每个规范化数据库文件身份需要系统 Allow/Cancel，授权限当前命令会话；写入、ATTACH、PRAGMA 和动态库加载被拒绝，单语句查询有时间、行数及大小限制。`useSQL.permissionView` 提供 Full Disk Access 设置入口和 Retry；真实 macOS 系统隐私授权流程尚未验收。SQL 在会话宿主循环同步执行，不支持即时取消；SQLite progress 截止时间不构成任意系统 I/O 的硬超时。细节及实窗证据见 [兼容清单](compatibility.md)。

官方工具索引还列出 [`createDeeplink`](https://developers.raycast.com/utilities/functions/createdeeplink.md)、[`executeSQL`](https://developers.raycast.com/utilities/functions/executesql.md)、[`runAppleScript`](https://developers.raycast.com/utilities/functions/runapplescript.md)、[`showFailureToast`](https://developers.raycast.com/utilities/functions/showfailuretoast.md)、[`withCache`](https://developers.raycast.com/utilities/functions/withcache.md)、[`getFavicon`](https://developers.raycast.com/utilities/icons/getfavicon.md)、[`getProgressIcon`](https://developers.raycast.com/utilities/icons/getprogressicon.md) 和 [`OAuthService`](https://developers.raycast.com/utilities/oauth/oauthservice.md)。其中 AppleScript、SQL、浏览器内容读取和 OAuth 的宿主权限边界需要单独审计，不能直接放开给不可信扩展进程。

`showFailureToast` 已支持失败提示、自定义标题/消息/主操作和按需 Copy Logs；公开扩展的 Report Error 提交流程仍未实现。通用 `OAuthService` 已实现令牌复用、自动刷新、JSON/表单编码及响应解析器，`withAccessToken`/`getAccessToken` 已接入；Asana、GitHub、Google、Jira、Linear、Slack、Zoom 的 provider presets 已接入，但必须使用 XCast 自有 client ID/relay，未复用 Raycast 身份。`withCache` 已实现参数缓存、失效时间、校验、清除、Date/Buffer 结果恢复与类型化参数身份；`getProgressIcon`、`getAvatarIcon` 与 `getFavicon` 已实现 SVG 图标或 favicon 来源/fallback；`createDeeplink` 已支持命令/脚本参数、context 和 fallbackText；`runAppleScript` 已通过受控宿主执行并支持取消/解析器。OAuth 回调、PKCE、自有原生 URI、权限边界与显式 HTTPS relay/CIMD 配置见 [OAuth 回调研究](raycast-oauth-research.md) 和 [配置指南](oauth.md)。

## Manifest、生命周期和发布能力

官方 [`Manifest`](https://developers.raycast.com/information/manifest.md) 与 [`Lifecycle`](https://developers.raycast.com/information/lifecycle.md) 文档规定命令、参数、偏好、后台刷新、deeplink 与扩展目录结构；[`Publish`](https://developers.raycast.com/basics/publish-an-extension.md) 和 [`Install`](https://developers.raycast.com/basics/install-an-extension.md) 规定商店发布、安装、更新和签名流程。当前 XCast 支持基础命令、本地目录注册、后台/菜单栏命令及 `xcast://` 命令和脚本 deeplink。外部 deeplink 在确认前解析唯一已注册身份，取消保留原视图；参数、context 和 List/Form fallbackText 已实窗验收。`launchCommand` 已支持完整 owner/extension/command 身份、跨扩展系统权限确认、前台跳转、后台执行和菜单栏会话替换，宿主只接受一次性匹配的已批准前台 dispatch。扩展商店、完整 manifest schema、完整后台刷新调度及发布更新仍是缺口。

官方命令调用约定见 [`Command`](https://developers.raycast.com/api-reference/command.md)：跨扩展调用必须提供 `extensionName` 和 `ownerOrAuthorName` 并向用户请求许可；`fallbackText` 在成功启动时传给搜索栏/表单，而调用 Promise 不等待目标命令执行结束。XCast 保留自己的应用身份和 URI，不接管 Raycast 的 URL handler。

## 与 XCast 当前清单的对应关系

| 官方能力 | 当前证据 | 下一步验收 |
| --- | --- | --- |
| Detail Markdown 图片、尺寸、tint | assets 图片与尺寸、十六进制和 CSS 命名色 tint 已在 XCast 实窗验收；语义色已支持 | 验收更多图片格式和布局 |
| Browser Extension | 隔离 Chrome + XCast 实窗已读到 tab、HTML、文本与 Markdown；断连与缺省 selector 有回归测试 | 普通安装、其他浏览器、reader mode 与每扩展权限验收 |
| Window Management | macOS 可见窗口查询、bounds 写入已实窗验收；桌面列表仅覆盖当前屏幕 | 全屏、跨 Space 的桌面枚举与移动、其他显示器验收 |
| `@raycast/utils` hooks | 已接入 11 个 hook；流式 AI、排序持久化、useFetch、useSQL、useExec、useStreamJSON 和 Retry 已有桥接测试/部分实窗证据 | 继续核验已有 hook 的边界语义与权限流程 |
| OAuth 回调及工具 | 已实现自有 App/AppURI、显式 Web/CIMD 配置及 XCast Loopback；PKCE、Keychain、注销撤销；通用 OAuthService、自动刷新、wrapper/helper | form/JSON OAuthService 的授权、重启恢复、刷新、503 与 Retry 已实窗验收；继续内置提供商预设、自有 HTTPS 服务部署、真实提供商验收与扩展网络客户端适配；不能直接复用只注册 Raycast 回调的应用 |
| 命令、Manifest、生命周期、商店 | 本地注册、确认后 deeplink 和跨扩展 launchCommand；前台/后台/菜单栏、参数及预填 | 完整 schema、后台刷新调度、商店安装更新验收 |

