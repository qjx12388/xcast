# Content documents and metadata

This is an XCast storage and transfer contract, not Raycast's file format. The
[reference research](evidence/2026-11-14-r3-snippet-metadata/reference.md) establishes
documented snippet tags and single-tag filtering, but does not establish their
normalization rules or rich-content representation. The
[decision](adr/0001-versioned-content-documents.md) records why this contract
precedes tag editing and rich snippets.

An **entry** contains identity, kind, title, subtitle and plain-text target. A
**content document** combines that entry with **content metadata**: ordered tag
labels and a requested snippet keyword. Tags apply to Snippets and Quicklinks;
keywords apply only to Snippets. Local use requires no account. This slice adds
no tag editor, tag filter, tag namespace manager or rich-body format.

Tags preserve exact spelling, case and order. XCast currently allows at most 32
labels of 128 UTF-8 bytes each and rejects whitespace-only labels and exact
duplicates. These bounds are XCast choices, not observed Raycast limits. Keywords
use the existing expansion validator. An **active keyword** has the unique local
registration used by the expansion helper. A duplicate received by sync or shared
import retains its requested keyword but is inactive; it cannot trigger a second
expansion. Explicit local keyword assignment still rejects collisions. Reassign
or remove an inactive keyword to resolve the collision.

## Wire and compatibility

Empty metadata encodes as the existing Entry JSON. Nonempty metadata encodes as:

```json
{
  "version": 2,
  "entry": {
    "id": "example",
    "kind": "snippet",
    "title": "Example",
    "subtitle": "",
    "target": "Hello"
  },
  "metadata": {"tags": ["Work"], "snippet_keyword": ";example"}
}
```

Decoding rejects unknown versions and unknown fields at every level, including
legacy Entry fields. This prevents a newer shape from being silently reduced to
text. It does not implement Raycast JSON or `.rayconfig` import/export. Existing
Quicklink application/icon metadata is outside this document and does not gain
transfer support from it.

Private sync validates all downloaded content collections before merging any of
those documents or uploading pending changes. A 64 MiB aggregate staging limit
fails safely; a larger backlog cannot progress until reduced or staging is
redesigned. Metadata participates in pending changes, atomic local saves, conflict
copies and tombstones. Private encryption retains the full document inside the
existing authenticated payload; team-shared content remains readable by the
server under its existing membership and owner checks.

The first metadata-capable open queues existing local snippet keywords once,
including previously uploaded entries. This makes their metadata eligible for
transfer and preserves it in conflict copies if older remote content arrives.
The marker and queue changes commit atomically; reopening does not continually
requeue acknowledged documents. Per-snippet enabled state and global expansion
settings remain local.

Team sharing uses `/v2/teams/{team}/shared` and its item routes. The desktop
requires the v2 server route even for a metadata-free publication; an old server
returns an upgrade error, with no v1 fallback. Legacy v1 reads reject records that
require the new document format. One versioned item makes the entire v1 team
catalog return an upgrade error; omitting that item would make old revocation
logic mistake it for a removed publication. Imported snapshots include metadata
so tag or keyword customization survives revocation as a detached local copy.

Use separate profiles for older binaries. An old client on another profile fails
when decoding a versioned document; stale private writes also face existing
revision checks. **Opening an upgraded local database with an older binary is
unsupported**: that binary may already hold the latest revision and write without
understanding the side tables. These protections do not cover arbitrary API
writers or claim universal mixed-version safety.

Older saves could leave a keyword attached to a body that exceeds expansion
limits or has malformed arguments. Such a document fails transfer validation
without changing the saved content. Remove its keyword, or correct the body, to
resume transfer. Ordinary large plain-text snippets with no keyword remain
supported. This recovery is an XCast compatibility boundary, not a reference
validation claim.

## Remaining fidelity work

Observe native tag creation/editing, normalization, management and filtering;
then expose the verified tag workflow in both clients. Determine a structured
rich-body contract from controlled reference observations before implementing
editing, paste and expansion. Preserve supported representations through sync,
sharing and eventual backup/restore. Native Windows validation stays open by user
choice; no host macOS GUI, clipboard or Keychain acceptance is claimed here.
