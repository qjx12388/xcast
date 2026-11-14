# R3 macOS snippet launch/copy rendering — partial

Ordinary macOS snippet launch and argument submission now render original
`{date}`, `{time}`, `{clipboard}` and `{uuid}` tokens once before copying.
Argument values, defaults and clipboard contents remain literal; saved templates
are unchanged. Copy retains its existing empty/large output behavior, while
automatic keyword expansion retains its 1–16,384 UTF-16-unit result limit.
Clipboard context uses the existing privacy-checked bridge with a 128 KiB UTF-8
read limit. Missing/private context fails before copy; an argument form remains
open on failure. The clock subprocess runs only for original date/time tokens.

## Automated checks

Retained logs are in [automated](automated/):

| Command | Result |
| --- | --- |
| `cargo test -p xcast-core --features ai` | 101 passed; doc tests passed |
| `cargo test -p xcast-desktop` | Initial run: 306 passed, one OAuth worker timeout |
| `cargo test -p xcast-desktop extension::tests::oauth_service_refresh_and_retry_through_sandboxed_worker -- --exact` | Isolated retry passed |
| `cargo test -p xcast-desktop -- --test-threads=4` | Full rerun: 307 passed |
| `cargo build -p xcast-core --features ai` | Passed |
| `cargo build -p xcast-desktop` | Passed |
| `cargo build -p xcast-desktop --release` | Passed |

Tests cover literal inserted values, original-token clock detection, argument
submission, empty/large copy output and preserved keyword expansion limits.
Existing compiler/dependency warnings remain in the logs.

New release binary SHA-256:
`d6b65a8d13b9b6c46eed43c89fcca78d9d01fbe0fdd183df3a34263f58b58486`.
This binary has not passed native snippet-copy acceptance.

## Native evidence and open gates

The [macOS editor suite](macos-editor/README.md) passed on the preceding binary
SHA-256 `215f4cea3a9dd997bc1c30eeb859c7445a3d7c18a0c609f8d03a6ac9200d7171`.
It does not validate the new copy path. An earlier multiline save failure did
not reproduce in focused probes; its cause remains unknown. An unrelated
authentication overlay discovered during screenshot review limits visual
evidence; the screenshot is omitted and no prompt was interacted with.

`scripts/acceptance/emoji-ai-window.py` has a source-reviewed,
syntax-checked `XCAST_SNIPPET_COPY_PROBE=1` mode. It uses isolated snippets and
checks dynamic copy, literal argument/default tokens, missing/private clipboard
failure, large output and unchanged stored templates. It also checks pasteboard
ownership before restoring. Its assumption about a single pasteboard count
increment still requires a native run. No copy-probe result is claimed here.

Native work stopped when `loginwindow` became foreground. Resume only on an
available, unlocked desktop without authentication UI. Windows native validation
remains open by user choice after GitHub Actions billing blocked execution.
Linux/Windows and preview template execution are outside this slice.

The [Raycast reference probe](reference/README.md) establishes only that two
`{uuid}` tokens showed the same lowercase value in one preview. Actual copy,
freshness and keyword insertion semantics remain unverified. XCast currently
uses a fresh uppercase UUID v4 per occurrence; this is not a fidelity claim.
Rich snippets and full R3 parity remain open.

`SHA256SUMS` identifies the retained artifacts. `source-sha256.txt` identifies
the tested Rust sources and the prepared acceptance script.
