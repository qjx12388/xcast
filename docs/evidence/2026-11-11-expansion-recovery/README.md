# 历史输入异常的后续排查（2026-11-11）

## 当前状态

临时产品升级/UI 探针已移除，前一 standalone 构建（executable SHA-256 `af634e70ae9124c4b5f2ec5869ee9c9ee4b26cb5c8c852db8c55acc48f581024`）通过严格签名检查、workspace 串行测试 290/290 和严格遮挡升级验收；见[构建记录](../2026-11-10-upgrade-timeout/publication-build-validation.json)及 [attempt-28](../2026-11-10-upgrade-timeout/attempt-28.json)。当前新包加入同批 AX focus/set 修复并通过严格签名和 291 项串行测试，见[当前构建记录](../2026-11-10-upgrade-timeout/final-batch-build-validation.json)；系统解锁后，debug 和最终包各通过 10 轮纯 AX focus/value batches，包含实际持久化字段。这些结果不替代最终输入 GUI 验收。

最终文本 GUI 15 项验收两次被安全输入前置检查阻止，不能报告 15 项通过。当前系统安全输入为 true，登记的进程为仍存活的 iTerm2；iTerm 菜单显示横线而非勾选，该状态及官方源码含义见 [安全输入诊断](secure-input-diagnosis.md)。用户目前不便重启 iTerm，先继续容器任务，待输入状态恢复后再执行键盘最终验收。

本轮确认并修复两个独立缺陷：忙碌编辑器令 AX 查询超过一秒时，helper
过早取消并丢弃后续输入；helper 不读 stdin 时，主界面同步写管道可能阻塞。
它们不能证明历史首次零字节、漏单个字符、一次 Tab 失败或 Upgrading 停留的原因。

## 忙碌编辑器的受控红绿

使用自有 AppKit 编辑器，连续输入两次最大正文关键词。编辑器仅在收到首个长
Unicode 事件时阻塞主线程 1.5 秒；helper 保持相同配置、前台应用和目标字段。
临时 helper 只记录类别、计数与单调时间，不记录正文或键值。

原一秒期限的实际失败命令：

```sh
python3 docs/evidence/2026-11-10-expansion-timeout/queue-probe.py --consecutive --stall-first-body
```

只得到 32,772 / 65,538 字节，编辑器收到 31 个事件。编辑器忙碌区间为
60597.635–60599.136；helper 在 60597.722 首次记录同应用的 AX 查询失败，
60598.819 取消，仍有 5 个缓冲事件。编辑器没有失活或安全输入 true 的采样。
取消后探针的 sameApp=false 来自清空的目标，不能解释为应用发生了切换。

修复将持续 AX 不可用的取消期限从一秒改为五秒。期间仍停止投递；恢复前仍验证
原来的安全字段，真实焦点变化、安全输入和其他取消条件仍然有效。诊断命令：

```sh
python3 docs/evidence/2026-11-10-expansion-timeout/queue-probe.py --consecutive --stall-first-body --repeat 3
```

三次均得到完整 65,538 字节、51 个编辑器事件。固定结果与四组 helper/editor
日志见 [controlled-results.json](controlled-results.json)。当前脚本可加
`--one-second-deadline`，只在临时 helper 中恢复旧期限以重放红测；该选项不修改产品。
`body-post` 仅代表投递请求，完整输出比对才是编辑器接收验收。

新增最终 bundle 用例使用相同编辑器阻塞，不对产品 helper 插桩。

## helper 管道阻塞

旧同步实现使用不读管道的子进程测试：

```sh
cargo test -q -p xcast-desktop response_does_not_block_when_helper_does_not_read -- --test-threads=1
```

断言 `respond blocked on a full helper pipe` 失败，见 [pipe-red.log](pipe-red.log)。
现在配置和交互回复共用一个后台 writer，最多排队八帧，按顺序完整写入。主界面只
尝试入队；队列满或断开时停止 helper、清空配置并报告错误。异步实际写失败在下次
同步或响应时发现；入队成功不等于 helper 已收到。回归覆盖顺序、1 MiB 帧、满队列、
关闭管道及 helper 清理，Swift 自测覆盖短暂停顿和五秒以上取消。

独立验收数据未配置文本展开，不能把此管道问题归因为历史升级界面停留。

## 首次空输出、Tab 与验收前置条件

本轮一次 XCast 尚未启动的输入对照得到零字节、零键事件。AX 字段 focused 为真，
但发送开始时编辑器 active/keyWindow 为假；因此仅凭 AX 字段焦点不能判断前台就绪。
验收现在等待真实前台，并在每次普通输入前检查安全输入。修正等待后旧 bundle
完整 14 项通过。此验收竞态不证明此前产品首次空输出的原因。

本轮新 helper 的 Tab 首次输入对照 3/3、缓冲 xyz 3/3，以及带共同时间戳的连续展开
3/3 通过。另一次自然连续展开失败时缺少共同时间戳，不能确认取消当时是否仍前台。
历史漏单个字符和单次 Tab 的证据仍不足，保留待定位。

最终 bundle 第一次回归通过无 XCast 对照后，下一项输入前的 guard 检测到系统安全输入
开启并退出；没有向该用例发送事件。登记进程已不存在，不能归因于 iTerm2 或 WPS。
后续复查恢复 false。该次为历史阶段记录；最终 15 项验收的当前阻塞状态见上文。

## 构建与边界

此前构建摘要见 [build-validation.json](build-validation.json)；前一无临时产品升级/UI 探针的 standalone 构建、严格签名、290 项串行测试与遮挡升级验收见[构建记录](../2026-11-10-upgrade-timeout/publication-build-validation.json)；当前包的 291 项测试及严格签名见[当前构建记录](../2026-11-10-upgrade-timeout/final-batch-build-validation.json)，解锁后 debug 和最终包各通过 10 轮纯 AX focus/value batches；这不覆盖最终键盘、模板或人工 VoiceOver 验收。最终输入 GUI 验收仍受安全输入状态阻止。
超过五秒的 AX 不可用仍会取消并丢弃待插入文本和缓冲事件；已插入内容不能回滚。
物理键盘、marked IME、干净 Mac 安装及正式 Developer ID/公证仍未验证。
