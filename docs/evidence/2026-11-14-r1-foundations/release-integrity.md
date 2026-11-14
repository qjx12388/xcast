# GitHub release integrity gate

The release workflow creates a GitHub draft, verifies its complete uploaded inventory and downloaded bytes against the staged SHA256 manifest, and publishes only after verification succeeds. A failed check leaves the draft unpublished.

On 2026-11-14, `python3 scripts/acceptance/release-integrity.py` passed 14 isolated cases using a mock GitHub CLI: a valid draft; missing, extra and duplicate inventory entries; corrupt uploads; changed uploaded manifest; missing and extra downloaded files; a published release; failed view and download commands; and malformed, duplicate and incorrect staged checksums. Python compilation and `git diff --check` also passed. The installed `gh` help lists `isDraft` and `assets` as release view JSON fields and documents downloading all assets from a specified release.

These tests do not contact GitHub or validate real draft behavior, runner permissions, network failures beyond command exit status, or changes to a draft between verification and publication. No real release was created for this check.
