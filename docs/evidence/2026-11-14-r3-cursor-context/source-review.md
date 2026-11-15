# Independent cursor review

A separate agent reviewed the shared renderer, native helper protocol, desktop
callers and portable copy adapter. It found a pre-insertion target-validation
race: Swift String equality accepts canonically equivalent Unicode text even
when its UTF-16 representation has changed. With an unchanged saved selection,
that could select the wrong replacement range.

The helper now compares the complete saved text as exact UTF-16 units and
revalidates the keyword plus delimiter at the saved position before selecting
anything. Its self-test includes different NFC/NFD text at the same selection
position. This is a deterministic safety regression; it does not reproduce a
physical user race in a real editor.

The review found no further concrete issue in structural marker offsets or
protocol validation. It identified native AX insertion, focus/value/selection
changes and post-insertion warning delivery as acceptance needs. The native
harness and retained results cover only the workflows explicitly listed in the
README; passing source tests does not close other native gates.

Only exact `{cursor}` is recognized. Cursor modifiers remain literal under the
existing unknown-token policy. This was clarified as the intended limited
contract, not silently counted as modifier fidelity.
