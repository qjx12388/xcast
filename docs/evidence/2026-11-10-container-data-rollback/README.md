# Docker 容器和数据卷回滚验收

2026-11-10，使用本机 Docker 和 `target/debug/bundle/XCast.app` 原生界面运行 `python3 scripts/acceptance/docker-managed.py`。可执行文件 SHA-256 为 `d39a89ce70ce89e2f5e01173130e6bf6d4ad90a7c372d54aa5e967c822314866`。结果与命令输出见同目录的 `result.json` 和 `native.log`。

`cargo test --workspace` 全部通过：46 core、214 desktop、5 server，共 265 项，见 [workspace.log](workspace.log)。`scripts/bundle-macos.sh --standalone` 构建与严格签名校验通过，见 [bundle.log](bundle.log)。运行时测试还覆盖历史共享卷拒绝回滚、停止失败或未停止时禁止复制，以及复制失败后的恢复。

验收通过：安装失败后重试及发现；升级时复制 v1 数据到独立卷；取消确认后 v2 镜像、卷及数据保持不变；确认回滚后恢复原卷和 v1 内容且不存在 v2 新文件；失败镜像确实向其副本写入数据后退出，原容器和原卷仍恢复 v1。按本次运行的 runtime 标签核验，清理后容器和卷均为零。测试仅验证该 fixture 和上述路径，并非所有第三方镜像或异常中断的完整认证。

首次脚本假定确认按钮的 AX 标签为其可见标题，实际 AX 使用通用提交标签；第二次假定 Escape 返回连接列表，实际返回根搜索页。两次均在安装和升级检查通过后因脚本等待超时而结束，随后修正脚本并重跑通过；没有将它们记为产品功能通过。验收未保存运行时凭证配置或原始 GUI 日志。
