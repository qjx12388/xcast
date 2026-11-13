# 应用图标缓存修复

日期：2026-11-12。使用独立临时数据库、空图标缓存及自有测试窗口；没有启动 Sublime、IDEA 或测试目标应用，没有合成键盘输入。

## 根因与修复

旧版只使用 `NSWorkspace.iconForFile`，磁盘缓存按路径生成后永久复用。尚未被 macOS 正确识别的应用可能返回默认图标；后续资源补齐或应用更新不会让旧 PNG 失效。此外，界面等待整批图标全部完成才显示结果，失败结果也一直保留在内存中。

现在直接读取应用 `Info.plist` 声明的 `CFBundleIconFile`，兼容带和不带扩展名，其他格式仍由 NSWorkspace 后备处理。缓存包含应用、plist 和图标资源的元数据，使用新版本缓存键绕过旧 PNG。图标逐个显示；每轮现有应用扫描会清理过期内存结果并重试失败项，更新感知约 60 秒。

## 验证

| 检查 | 结果 |
| --- | --- |
| 修复前回归 | 从未启动的测试应用，补齐图标后仍得到旧占位图，测试失败：[regression-red.log](regression-red.log) |
| 修复后回归 | 不启动应用便可获取图标；资源替换后缓存失效；带和不带扩展名均通过：[regression-green.log](regression-green.log) |
| 桌面测试 | 276 项通过：[desktop-tests.log](desktop-tests.log) |
| 独立 Release | 构建及深度严格签名检查通过：[release-build.log](release-build.log)、[signature.log](signature.log) |
| 空缓存原生界面 | Sublime 和 IDEA 均显示自带图标：[sublime.png](sublime.png)、[idea.png](idea.png) |
| 运行中资源变更 | 无可执行文件的测试应用，图标从 Calculator 换为 Sublime 后自动更新：[变更前](never-launched-before.png)、[变更后](never-launched-after.png) |
| 运行版本 | 已重新启动修复后的应用，保留用户数据：[installed.json](installed.json) |

原生验收结果及二进制哈希见 [result.json](result.json)。验收仅查询新实现已经生成的缓存文件，不通过测试探针生成图标。截图已人工检查。

复现命令，从仓库根目录运行：

```sh
cargo test -p xcast-desktop file_icon::tests::unlaunched_app -- --nocapture
cargo test -p xcast-desktop
scripts/bundle-macos.sh --release --standalone
python3 scripts/acceptance/application-icons.py docs/evidence/2026-11-12-application-icons
```

## 边界

本机 Sublime 和 IDEA 已经被打开过，因此无法用它们恢复用户最初遇到的 macOS 缓存状态；原缺陷的红绿验证使用从未启动的临时应用。原生验收证明新实现在 XCast 空缓存中可显示二者的正确图标，并能自动刷新资源变化。未遍历全部应用或全部图标资源格式；资产目录等仍依赖 macOS 后备查询。本轮未进行实体键盘/IME、真人 VoiceOver、干净 Mac 或公证验收；签名为 ad-hoc。
