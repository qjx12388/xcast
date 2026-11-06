# Acceptance evidence

Archive new acceptance evidence in `docs/evidence/YYYY-MM-DD-slug/` and commit it
with the corresponding change. Reference that directory from
`docs/compatibility.md`; temporary paths alone are not durable evidence.

Keep test logs, screenshots of isolated fixture windows, and the synthetic
assertion output needed to reproduce the conclusion. Record the command,
result, and any untested boundary. Do not archive credentials, real user data,
generated app/helper binaries, dependency trees, or entire runtime databases.
Do not describe OCR or SDK name coverage as visual parity.

Historical `/tmp` evidence is left as recorded; new runs use this archive.
