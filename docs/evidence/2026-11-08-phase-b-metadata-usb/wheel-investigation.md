# Synthetic wheel-event delivery

The unchanged full ActionPanel assertion sometimes retained top rows after one
-4000 pixel wheel event. This was a visible failure, not just OCR. All failed
full runs remain preserved. Focused probes opened the same panel, verified the
first row, moved to window-relative (430,320), posted one event and checked the
last row after 0.5 seconds. Second events were diagnostic observations only;
they did not turn a failed first event into an acceptance pass.

| Probe | First-event passes | Result |
| --- | --- | --- |
| Original helper, uninstrumented app | 11/12 | Failed |
| Panel event logging | 9/12 | Failed |
| Global GPUI dispatch logging | 10/12 | Failed |
| Longer 0.4s pause before posting | 18/24 | Failed |
| HID + annotated-session event taps | 11/12 | Failed |
| Session-layer injection | 22/24 | Failed |
| Helper lives 100ms after HID post, instrumented app | 24/24 | Passed sample |
| Helper lives 100ms after HID post, final uninstrumented app | 48/48 | Passed sample |

The global-dispatch probe posted 14 events but recorded only 12 GPUI Capture
callbacks and 12 panel callbacks. Received events had the expected position,
delta and modifiers, and changed the offset. In the paired system-tap probe,
the failed first event still targeted XCast PID 7381 at the expected desktop
point (955,667). This narrows the missing delivery to a stage before GPUI window
dispatch. It does not identify the exact macOS/AppKit cause.

The shared acceptance helper now waits 100ms **after** asynchronous posting
before its source process exits. It still posts one identical HID event. No
retry, viewport workaround or relaxed assertion was added. The 48 final trials
assert that every first event succeeds. This is a tested mitigation; it does
not prove that source-process lifetime caused every prior loss, guarantee
future delivery, or establish physical trackpad behavior. No wheel-specific
production workaround was added. All temporary `WHEEL_PROBE` callbacks and
logging were removed before the final build.

[Machine-readable counts](wheel-summary.json), per-probe results and representative
first/second screenshots are archived. The post-event pause and session-layer
helper variants are retained as Swift source; the original helper is retained
as `wheel-baseline-helper.swift`. Historical `wheel-probe.py` and
`wheel-settle-probe.py` resolve the shared helper from the checkout: reproducing
baseline delivery requires compiling that retained baseline helper instead of
the final helper. `wheel-final-probe.py` uses the final shared helper and fails
unless all 48 first events pass. Run these opt-in probes from the repository
root with an unlocked, idle Mac; run no other native GUI suite concurrently.

`wheel-instrumentation.patch` preserves the temporary Rust diagnostics for
reproduction only. It is absent from production source and the final bundle.
`wheel-event-tap.swift` preserves the two listen-only system taps; neither tap
modifies events. Full suite results and the final bundle hash are documented in
the main evidence README.
