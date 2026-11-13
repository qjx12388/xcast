# 本机运营、SDK 与双协议 AI 验收

日期：2026-11-12。仅使用本机 Docker、独立临时测试数据和自有回环 HTTP 模拟接口；未访问 OpenAI 或 Anthropic 服务。未向公网部署或向公共 npm 发布。

## 已通过

| 检查 | 结果与记录 |
| --- | --- |
| 桌面端单元测试 | 275 项通过：[desktop-tests.log](desktop-tests.log) |
| 核心库单元测试 | 57 项通过：[core-tests.log](core-tests.log) |
| Bridge 测试 | 254 项通过：[bridge-tests.log](bridge-tests.log) |
| 容器运行时测试 | 11 项通过：[runtime-tests.log](runtime-tests.log) |
| 扩展脚手架测试 | 2 项通过：[scaffold-tests.log](scaffold-tests.log) |
| 本机运营 | 重复 setup 和发布、批准、举报、下架、恢复、安全停用及举报结案演练通过；本轮版本 1.3.0：[operations-rehearse.json](operations-rehearse.json) |
| 独立 SDK | 本机 Verdaccio 发布、干净目录安装、类型检查、宿主及无网络容器 hooks 渲染通过：[sdk-result.json](sdk-result.json) |
| 双协议 AI | OpenAI / Anthropic 的 CLI 模型列表与附件、原生模板切换、输入编辑、工具开关、继续与重试、停止后丢弃迟到内容、加密历史均通过：[result.json](result.json) |
| Release | 独立打包与严格深度签名检查通过：[release-build.log](release-build.log)、[installed.json](installed.json) |

原生界面证据为 `openai-form.json`、`anthropic-form.json` 及对应的 `*-stopped.json` AX 快照。验收使用 AX 值设置与按钮操作，没有合成键盘输入。

## 复现入口

从项目根目录运行。运营演练会新增演示版本，SDK 验证仅向本机注册表发布。

```sh
cargo test -p xcast-desktop
cargo test -p xcast-core
node --test extensions/bridge/*.test.mjs
node --test extensions/runtime/*.test.mjs
node --test scripts/create-extension.test.mjs
python3 scripts/local-operations.py self-test
python3 scripts/local-operations.py setup
python3 scripts/local-operations.py rehearse
python3 scripts/local-npm.py
scripts/bundle-macos.sh --release --standalone
python3 scripts/acceptance/local-ai.py docs/evidence/2026-11-12-local-ecosystem-ai
```

验收后的应用已从 `target/release/bundle/XCast.app` 重新启动，既有用户数据保留。可执行文件 SHA-256：`b1b7094090ba512cada640258ea025e14b27036381a37d10262ae9b6dee57ecb`。用户 AI 配置仅创建私有空白模板，未发送请求；密钥不包含在证据中。

## 未覆盖及边界

真实供应商、模型名与网关兼容性由用户填写配置后手动验证。本轮未实际选择原生文件选择器中的文件或向外部应用插入结果；未进行实体键盘/IME、真人 VoiceOver、干净 Mac 或公证验收。当前签名为 ad-hoc。

附件使用关键词分块检索，模型引用尚未核验是否支持结论；停止生成阻止 UI 后续更新，但后台网络读取可能持续至超时。SDK utils 尚无类型声明，不能据此认定完整 Raycast API 兼容。扩展的实际权限边界及 OCI 已知 digest 限制见[使用说明](../../local-ecosystem.md)。
