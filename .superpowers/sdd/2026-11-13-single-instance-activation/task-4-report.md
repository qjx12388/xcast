# Task 4 report: GPUI 启动与二次激活接线

## 修改内容

- `crates/xcast-launcher/src/main.rs`
  - imports:`anyhow::Context as _`（避免与 gpui `Context` 重名）、`std::path::Path`、`xcast_launcher::instance::Claim`。
  - `main()` 顺序:`i18n` 初始化 → `--list-apps` 早退（claim 之前，保持不变）→ 参数校验 → 解析一次 `data_dir = default_db_path().parent()`（缺父目录报 "XCast data directory is missing")→ `xcast_launcher::instance::claim(&data_dir)`,`Claim::Forwarded` 直接 `return Ok(())`（不开窗、不开 Store)→ `Store::open`。
  - `primary` 被 move 进既有 `cx.spawn` 100 ms 循环，flock/socket listener/（Linux)D-Bus 注册随窗口事件循环存活；窗口关闭 → `handle.update` 失败 → 循环退出 → primary drop 释放 claim。
  - 新增共享 helper `activate_launcher(this, window, cx)`:`window.activate_window()` + focus 到编辑器标题或搜索框。100 ms tick 内用合并布尔：`primary.activation_pending()` 排空事件并与 `GlobalHotKeyEvent` Pressed 合并，统一调一次 `activate_launcher`。**不调用 refresh、不重置 editor、不清查询、不改 selection**。
- `scripts/acceptance/single-instance-linux.py`（新增，仅 brief 初始场景，不含 Task 5 矩阵）
  - `start(profile)`：隔离 `XCAST_DATA_DIR` 起真实二进制，等待并返回进程与其唯一可见 XCast 窗口 ID(xdotool `--onlyvisible --pid --name XCast`)。
  - 场景：第二个进程 `subprocess.run(timeout=10)` 必须 `returncode == 0`;`windows_for(primary.pid) == [primary_window]`;`xdotool getwindowfocus` 断言焦点回到主窗口（gpui X11 `activate()` 走 `set_input_focus`，裸 Xvfb 无 WM 下亦可观测）。
- `crates/xcast-launcher/src/instance/mod.rs`:**无需修改**——`claim`/`Claim`/`Primary::activation_pending` 在 Task 1-3 已 pub;brief 的 `git add` 对其为 no-op。

## TDD red/green 证据

### Red（旧 main.rs,HEAD 5dbf5b5)

macOS 真实运行（`/tmp/single-instance-macos.py`，验收脚本的 macOS 临时镜像，未提交）:

```
GUI assertions: SKIPPED (session locked or no AX)
subprocess.TimeoutExpired: Command '[...]/target/debug/xcast-launcher' timed out after 10 seconds
RED_EXIT=1
```

即旧代码下第二个进程作为第二个 GUI 存活、10 秒不退出，与 brief Step 1 预期失败方式一致。

### Green（接线后）

同一 harness:

```
PASS: second launch exits after activating the primary (process-level only)
GREEN_EXIT=0
```

第二个进程经 Unix socket 转发激活并 `Ok(())` 退出（Forwarded 仅在收到 `ok\n` 后返回，故激活送达已被证明）;primary 进程保持存活。

**诚实声明**:macOS 会话当时处于锁屏状态（`native-ax --check` 报 `screenLocked=true`),AX 窗口计数与 frontmost 焦点断言被跳过；窗口唯一性与焦点恢复在 macOS 上未真实验证。Linux X11 验证见下节。

## Linux 容器验证（xcast-linux-test:1.99.1)

命令形态：`docker run --rm -v <worktree>:/build -v xcast-linux-cargo:/cache/cargo -v xcast-linux-target:/build/target -w /build -e CARGO_HOME=/cache/cargo -e RUSTUP_TOOLCHAIN=1.99.1-aarch64-unknown-linux-gnu xcast-linux-test:1.99.1`,cargo 全部 `--offline --locked`，未 apt、未更新 index、未访问网络/AI 服务。

本机镜像缺 Xvfb/xdotool,Linux 真实窗口验收未在本机执行,由 Task 5 Ubuntu CI 验证;不得视为已通过。

实际输出（2026-11-13，容器内真实执行）:

```
cargo build --offline --locked -p xcast-launcher
    Finished `dev` profile in 1m 06s        → BUILD_EXIT=0
dbus-run-session -- cargo test --offline --locked -p xcast-launcher instance::
    test result: ok. 17 passed; 0 failed    → INSTANCE_EXIT=0
dbus-run-session -- cargo test --offline --locked -p xcast-core -p xcast-launcher
    58 + 21 + 14 passed; 0 failed           → FULL_EXIT=0
xvfb-run -a python3 scripts/acceptance/single-instance-linux.py target/debug/xcast-launcher
    bash: line 9: xvfb-run: command not found → XVFB_EXIT=127
```

- build、instance 单测（真实 session bus）、core+launcher 全量测试均真实通过。
- **brief Step 4 的 xvfb acceptance 未运行**:镜像无 `xvfb-run`/`Xvfb`（也无 xdotool/xwininfo/wmctrl；本机其它 docker 镜像与 macOS 宿主同样没有 X11 server)，按约束不 apt、不装软件，故如实报告为受阻而非通过。脚本已通过 `python3 -m py_compile`，其场景逻辑由 macOS 临时镜像 harness 在进程级真实验证（见 red/green 节）；窗口/焦点断言待有 X11 的环境（CI Ubuntu job）执行。

## macOS 回归

- `cargo test --locked -p xcast-launcher instance::`:11 passed(lib),bin 0/14 filtered。
- `cargo test --locked -p xcast-core -p xcast-launcher`:58 + 15 + 14 passed,0 failed。
- `cargo clippy --locked -p xcast-launcher --all-targets -- -D warnings`：通过（仅上游 block/proc-macro-error2 future-incompat 提示）。
- `cargo build --locked -p xcast-launcher`：通过。

## 自审

- 顺序约束逐条核对：`--list-apps` 在 claim 前；claim 在 `Store::open` 前；Forwarded 在 Store/Application 之前返回。
- `Store::open` 会自建父目录（xcast-core/src/lib.rs:101-105);claim 侧 `claim_local` 也 `create_dir_all(data_dir)`(unix.rs:54),Windows/Linux 平台 claim 均不依赖 Store 先建目录；未在 main.rs 重复建目录。
- 激活路径只 `activate_window` + `focus`，无 refresh/清查询/改 selection/editor；全局快捷键与转发激活共用同一 helper，100 ms 合并排空。
- `primary` 的所有权：move 进 spawn 闭包，窗口循环退出即 drop；`open_window` 失败路径在 spawn 之前 return,primary 由 run 闭包持有并随 quit 释放，不泄漏 claim。
- anyhow `Context as _` 与 gpui `Context` 共存，无命名冲突。

## 疑虑 / 遗留

1. macOS 锁屏导致窗口唯一性与焦点恢复未在本机真实验证；解锁后重跑 `/tmp/single-instance-macos.py` 或等 Linux CI 的 xvfb 验收。
2. `single-instance-linux.py` 依赖 xdotool，裸镜像无该工具（见 Linux 验证节）;CI Ubuntu job 需确保 xvfb+xdotool 可用。
3. 未做 Task 5 的搜索/表单状态保持矩阵（按要求）。
