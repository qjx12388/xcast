# 自行配置 AI 服务

AI Commands 免账号使用，支持 OpenAI Chat Completions 和 Anthropic Messages 两种流式协议。没有默认服务器或默认模型，不会在启动、打开配置或打开命令时自动检查接口。填写配置后，由你手动发送或选择“检查模型”才会访问接口。本次验收只使用本机模拟服务，没有访问 OpenAI 或 Anthropic。

配置文件位于各平台的数据目录：macOS 为 `~/Library/Application Support/XCast/ai-provider.json`，Windows 为 `%LOCALAPPDATA%\XCast\ai-provider.json`，Linux 为 `$XDG_DATA_HOME/xcast/ai-provider.json`（未设置时为 `~/.local/share/xcast/ai-provider.json`）。应用中的“AI Commands → Open AI Configuration”可以直接编辑。初始模板保留空白，请自行填写：

```json
{
  "protocol": "openai",
  "base_url": "",
  "model": "",
  "api_key": ""
}
```

- `protocol`：`openai` 或 `anthropic`。
- `base_url`：包含 API 根路径，例如 `https://your-gateway.example/v1`。OpenAI 协议追加 `/chat/completions`，Anthropic 协议追加 `/messages`。不要填写完整的消息接口路径。
- `model`：你的服务支持的模型 ID。
- `api_key`：仅保存在本机配置文件。OpenAI 使用 Bearer，Anthropic 使用 `x-api-key` 和 `anthropic-version: 2023-06-01`。不复制到会话、GUI、Docker 或日志。

Unix 配置权限必须为 `0600`，不接受符号链接；编辑器改变权限时需对当前平台的配置文件运行 `chmod 600`。Windows 配置必须位于当前用户数据目录并使用当前用户 ACL。配置修改在下次操作时读取。仅接受 HTTPS 和回环 HTTP，不跟随重定向、不使用环境代理；URL 不得包含用户名、密码、查询参数或片段。请自行确认填入的服务可信。地址不是域名白名单，显式配置的 HTTPS 服务均可使用。

“检查模型”手动请求该 API 根路径下的 `/models`；部分兼容服务没有此接口，仍可直接填写模型并发送。当前支持上述两种流式文本与函数调用协议，不包含 OpenAI Responses、音频、图像、供应商专有思考块或所有网关变体。真实服务的能力与模型名需要你配置后验证。

## 命令与会话

启动器搜索“AI Commands”。macOS 提供询问、总结、翻译、改写模板，指令和输入预览可以单独编辑，也可显式带入已捕获的选中文本或剪贴板文本；带有隐私标记的剪贴板会被拒绝，总输入限制 40,000 字节。Windows/Linux 提供原生多行会话输入、历史列表和同一套附件/工具控制，Ctrl+Enter 发送，Escape 返回并停止当前生成；尚未移植 macOS 的总结/翻译/改写入口、复制/插入和系统选中文本捕获。

两端另有显式 AI Command 模板流程：先准备模板和引用片段快照，填写最多三个不同参数，再预览完整提示词，最后单独发送。参数支持名称复用、默认值和选项。根占位符及整个片段引用默认用 `"""` 包围；`raw` 关闭对应占位符的默认包围。片段内先按纯文本渲染，再应用外层修改器与包围；插入值不会再次解析，其中已有的三引号保持原样。这只是提示词格式，不是防提示注入的安全边界，原生 Raycast 的精确次序仍待验证。

模板可用已有日期/时间、UUID、剪贴板词法及 `{selection}`。macOS 使用已捕获的选中文本和有隐私检查的剪贴板文本；Windows/Linux 提供手动填写的 Selection Preview，不会自动读取其他应用选区，剪贴板占位符会明确报错。准备与预览不访问模型；更改模板或输入后需要重新预览，发送使用已展示的快照。模板渲染后上限为 40,000 UTF-8 字节。普通聊天、普通发送/继续、CLI 和重试不会自动展开占位符；重试使用此前已发送的提示词。保存命令库仍在 R6 路线图内。参见 [验收与限制](evidence/2026-11-14-r3-ai-field-references/README.md)。

发送前查看输入、附件预览和工具授权。生成中可以停止，完成后可以重试、继续或新建会话。会话保留模型、服务地址、协议、工具选项和附件；更改前三项后需新建会话，防止旧会话被意外发送到另一服务。新建会话清空附件并恢复工具默认关闭。已发送的数据和旧回答不能远程撤回。

历史最多 20 个会话、每会话 20 轮，加密内容包含附件文本。macOS 使用独立 Keychain 密钥；Linux 将随机密钥保存在同目录的 `0600` `ai-history.key`；Windows 用当前用户 DPAPI 保护该密钥。密钥不可用或历史损坏时保留原文件并阻止覆盖。可在会话列表选择“不保存历史”；此时新会话仅存内存，已有历史保留，直到明确清除。服务端如何保留发送的数据由你配置的服务决定。

## 工具与附件

工具默认关闭。开启后仅提供 `calculate` 和 `search_documents`：计算器和本次显式分享的附件搜索。宿主按工具名、参数结构、参数大小逐项校验，拒绝额外字段及未知工具；不提供 shell、任意文件读取、网络请求或写入工具。每次生成最多 4 轮模型请求、6 次工具调用，工具结果最多 32 KiB；总输出最多 45,000 字节。整体时限 180 秒，在事件边界检查；单次 HTTP 请求超时 90 秒。停止立即阻止后续内容写入界面，但等待网络的后台请求可能直到超时才退出。

附件必须通过原生文件选择器或显式 CLI 参数选取：最多 8 个 UTF-8 文本文件，单个 256 KiB、合计 1 MiB；支持 txt/md/csv/json/log/rs/js/ts/py，不接受二进制。预览显示文件名、大小及前 240 个字符；可一次移除全部附件。不会主动扫描其他文件。

检索按每 16 行分块，使用关键词和中日韩字符匹配，最多分享 6 个片段，每片段最多 1,800 字符；提供 `D1:L1-L16` 一类来源标记，并在回答后显示分享的来源目录。只将文件名和命中的片段发送给模型，不发送本机绝对路径。来源标记由模型引用，尚未自动核验引用是否真实支持结论；这不是语义向量检索或事实审查。模型输出和附件内容均视为不可信数据，结果使用前请自行判断。

## CLI 与离线协议验收

以下命令从项目根目录运行：

```sh
# 只创建空模板并打印路径，不发送网络请求；已有文件不覆盖
target/release/bundle/XCast.app/Contents/MacOS/xcast-desktop ai-provider init
# 以下两条由你在完成配置后手动执行
target/release/bundle/XCast.app/Contents/MacOS/xcast-desktop ai-provider models
printf '%s' '总结附件中的要点' | target/release/bundle/XCast.app/Contents/MacOS/xcast-desktop ai-provider ask /path/to/notes.md
# 按需在 ask 后加 --tools

# Windows/Linux 使用同一 CLI（Windows 可执行文件带 .exe）
target/release/xcast-launcher ai-provider init
target/release/xcast-launcher ai-provider models
printf '%s' '总结附件中的要点' | target/release/xcast-launcher ai-provider ask --tools /path/to/notes.md
```

CLI 从标准输入读取最多 40,000 字节，只读取显式列出的附件；`init` 不访问网络。macOS 开发者验收：`python3 scripts/acceptance/local-ai.py docs/evidence/2026-11-12-local-ecosystem-ai`。跨平台验收：`python3 scripts/acceptance/local-ai-launcher.py target/release/xcast-launcher`；Linux 真实 X11 窗口场景在 `xvfb-run -a dbus-run-session --` 下运行，让文件选择器 portal 继承显示环境。两个脚本都自行创建回环 HTTP 服务、临时配置和独立测试数据，不使用真实模型。
