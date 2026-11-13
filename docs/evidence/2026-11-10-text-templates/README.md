# 文本模板验收状态（2026-11-10）

调试 App 二进制 SHA-256：`147718a75e07a78c03e14d367320aa13faab38d1647db64d1eb2bfc859b637de`。执行 `python3 -u scripts/acceptance/text-template.py`，检查安全输入关闭后，真实 AppKit 自有编辑器中的 session tap 输入对照及以下项目全部通过：

- Space、Return、Tab 触发参数模板；重复参数、默认值、中文和参数中占位符字面值。
- Escape 保留关键词，目标内容被改动或焦点切换时拒绝替换，安全输入字段拒绝扩展。
- Space、Return、Tab 触发纯文本剪贴板模板；剪贴板测试前持久备份，测试期间校验未被外部更改，结束时逐 item、类型和字节检查恢复结果。

输入法已恢复，自有测试窗口及进程已清理。真实 marked IME 组合和物理键盘输入未在本脚本验证；系统的 HID tap 合成输入问题也尚未解释。workspace 测试为 49 core、230 desktop、5 server，合计 284 通过；它们不能替代上述原生验收。

helper CR/LF self-test 在修复前失败、修复后通过；workspace 测试日志为 `/tmp/xcast-crlf-workspace-tests.log`，284 项通过。

## 历史诊断

原生 GUI 验收尚未通过：在未启动 XCast 或文本扩展进程的输入对照中，自有编辑器处于前台，但合成键盘输入未写入编辑器。后续只读检查发现系统 Secure Keyboard Entry 处于开启状态，因此该对照不能用于判断产品行为。

`scripts/acceptance/text-template.py` 现在先运行 `native-ax --check-input`。Swift 辅助程序编译成功；当前静态检查报告 Accessibility 已授权、`secureInput=true`，打印关闭 Secure Keyboard Entry 的提示并以状态码 2 退出。Python 脚本语法检查通过。该预检不改变原有 `--check` 和 AX 操作的安全输入行为。

屏幕会话字典中两个候选锁屏键 `CGSSessionScreenIsLocked` 和 `kCGSSessionScreenIsLocked` 当前均不存在，无法据此验证锁屏时的键值；辅助程序会在任一键为 true 时拒绝继续。待安全键盘输入关闭后，仍需重新执行真实 GUI 验收，包括 Return、Tab 和真实输入法组合等尚未验证的情形。

调试构建二进制 SHA-256：`00926f88ef7aad0c0e2b1f19240b6f6743938f65b183c936456084253eabcbf1`。本次对照未写入剪贴板，测试窗口和进程已清理，输入法已恢复。

再次运行时，输入预检报告 `secureInput=false`，但未启动 XCast 的键盘输入对照仍未写入自有前台编辑器，故尚不能断定先前安全输入状态是唯一原因。参数和剪贴板模板的 Return、Tab 断言已加入脚本，尚未运行到这些断言。本轮未写入剪贴板；测试窗口和进程已清理，输入法已恢复。

随后在自有编辑器进行有界对照：实际发送进程报告 AX 与事件发送权限均为 true、安全输入为 false，编辑器处于活动状态且文本视图为第一响应者；HID tap 的合成按键未送达，而 session tap 按键送达并写入。此结果不解释系统 HID 链路为何失败，也不等于物理键盘验证。脚本改用 session tap 后，Space 触发的参数模板通过重复参数、默认值、中文及字面占位符检查。

Return 触发未弹出参数窗口。独立监听到的 Return 按键事件 UTF-16 为 `000d`，同一事件在自有 NSTextView 中产生 `0a`，模板测试中的 AX 文本后缀也为 `0a`；该结果与现有交互式替换对原事件分隔符精确匹配存在冲突。Return、Tab 和剪贴板路径尚待修复后重测。本轮未写入剪贴板，测试进程已清理。

参数窗口有两个字段：第一次 Return 将焦点移到第二字段，第二次 Return 才提交；通过自有窗口 AX 状态确认后，验收脚本已按此修正，先前单次 Return 造成的未提交不计作产品失败。
