# 保留卷管理与慢复制原生验收

2026-11-10，使用本机 Docker 和 `target/debug/bundle/XCast.app` 执行 `python3 scripts/acceptance/docker-volume-management.py`。最终包可执行文件 SHA-256 为 `749859e451ab01da50291d5f5b4007bafe173a5331cfedadfdcc20e5d63ad4c3`。结果、命令输出和按测试标签采集的容器状态分别见 `result.json`、`native.log` 和 `slow-stages.log`。

受控旧镜像的复制命令等待 65 秒后执行原始 cp；升级完成耗时 66.82 秒，新卷的文件 SHA-256 与原卷一致。保留数据页面未列出当前容器、previous 和外部测试容器引用的卷；取消删除后测试卷均保留，确认删除后仅选定的未引用卷被删除。最终按本次 runtime 标签检查，容器和卷均为零。

首次 fixture 构建因基础镜像默认用户无权修改 `/bin/cp` 失败，修正构建用户后重试。其后一次慢复制在 180 秒内一直显示升级中，原因未定位；隔离容器中同一 wrapper 在 65 秒后完成。下一次升级通过，随后发现保留卷列表为空；修复列表异步加载状态后，在最终包上完整重跑通过。该测试使用受控 fixture，不能证明任意大数据卷的复制性能，也不能排除先前升级等待问题再次出现。未保存运行时凭证配置和原始 GUI 日志。
