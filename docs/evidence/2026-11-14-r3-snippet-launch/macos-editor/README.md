# macOS snippet editor acceptance

On the desktop binary SHA-256 `215f4cea3a9dd997bc1c30eeb859c7445a3d7c18a0c609f8d03a6ac9200d7171`, `python3 scripts/acceptance/emoji-ai-window.py` ran with Accessibility trusted, screen unlocked, and Secure Keyboard Entry inactive. The original clipboard was restored and verified.

An earlier run failed at the multiline snippet save assertion: the expected body was `First line\nSecond line ❤️`, but the isolated database contained `❤️`; its title and keyword `;xcastacceptance` were saved. That run set the body through accessibility and immediately pressed Tab without first waiting for the body value to update. Timing may be relevant, but that run did not distinguish a harness race from a product defect.

A focused probe on the same binary subsequently saved the expected bodies using immediate accessibility entry, synchronized accessibility entry, and real keyboard entry. Its observations are in `snippet-body-probe.json`. The earlier failure did not reproduce and its cause remains unknown.

The full suite was then run with a wait for the body value before Tab and passed; `result.json` records its assertions. Accessibility was trusted, the screen was unlocked, Secure Keyboard Entry was inactive at preflight, and the original clipboard was restored and verified. A system authentication dialog was discovered in the screenshot only during subsequent evidence review; the secure-input owner at screenshot time was not recorded. The screenshot is omitted, and the dialog was not interacted with.
