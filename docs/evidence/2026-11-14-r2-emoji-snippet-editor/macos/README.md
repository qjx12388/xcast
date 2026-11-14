# macOS snippet editor acceptance — open

The final desktop binary SHA-256 is `08a34ead56cfa5f431329331506ce8c2faeea85f077c5410ebcfe178ef396669`. The intended command is `python3 scripts/acceptance/emoji-ai-window.py`. The final run stopped at its preflight check: macOS reported Secure Keyboard Entry active, owned by SecurityAgent. It stopped before clipboard backup or any test interaction; no final-build native result is claimed.

An earlier run against the nonfinal binary SHA-256 `1352f63ced29e83a62bbda38dd44a60f0b6425f496db0c571e281d2a7e8244c7` reached the new editor, saved a multiline snippet with a keyword, and then failed a combined assertion that the rejected draft retained all three field values. That assertion did not record the individual observed values, so the cause is not established. The clipboard was restored and verified.

A second nonfinal run added explicit waits for each draft field and distinct validation errors. It passed invalid and duplicate keyword validation, including unchanged snippets, keyword and sync rows, but could not complete after a desktop binary rebuild occurred during the run: a subsequent launch had an empty accessibility tree. Its mixed-build result does not establish final-build behavior. The clipboard was restored and verified.

The acceptance script now covers the simultaneous Name, Text and Keyword form; create focus and name selection; Tab traversal; duplicate names; multiline and keyword save; invalid and duplicate keyword rejection; edit focus and persistence after restart; and restoration of the emoji picker after save or cancel. These assertions still require a complete run on the final binary. Python syntax was checked; no screenshot or passing result is represented as final evidence.
