# Local release checks — 2026-11-10

The final Rust/native changes passed the following checks. The native
[accessibility run](../2026-11-10-accessibility/README.md) used this rebuilt bundle.
[Automatic-update acceptance](../2026-11-09-automatic-updates/README.md) retains
the preceding six successful installation/failure/tampering checks; that full
update cycle was not repeated here.

| Check | Result and retained evidence |
| --- | --- |
| `cargo test --workspace` | **239 passed**, zero failures: 43 core, 191 desktop, 5 server. [Test names and summaries](workspace-tests.txt) |
| `npm --prefix extensions/bridge test` | **250 passed**, zero failures. [Test names and summary](bridge-tests.txt). This preceding run is from the same worktree; bridge sources did not change afterward. |
| `scripts/bundle-macos.sh` | Development bundle rebuilt; plist and ad-hoc signature verification passed. [Build summary](bundle.txt) |
| `codesign --verify --deep --strict --verbose=2 target/debug/bundle/XCast.app` | Passed again after native acceptance. |
| `python3 scripts/acceptance/update-config.py` | Passed. |
| `cargo fmt --all --check` | Passed. |
| `cargo clippy --workspace --all-targets` | Completed successfully with warnings. [Warning summary](clippy.txt); this is not a warning-free or `-D warnings` result. |
| Python AST parsing / `bash -n` | New acceptance/configuration Python scripts and bundle/Sparkle shell scripts passed syntax checks. |
| `git diff --check` | Passed. |

[result.json](result.json) records the results. Logs are filtered to test names,
result summaries and warning headings; credentials, runtime databases, fixture
storage and disposable signing material are excluded.

The [security report](../../security-review-2026-11-10.md) records six fixed
findings, targeted regressions and the actual extension/script permission
boundary. No independent penetration test was performed. Developer ID signing,
notarization, clean-Mac distribution and public deployment remain deferred. The
development bundle still relies on this checkout and Node for extension use.
