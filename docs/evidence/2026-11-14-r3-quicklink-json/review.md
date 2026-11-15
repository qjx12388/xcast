# Quicklink JSON source review

Reviewed the core JSON parser, import transaction and export path, and the
desktop and portable transfer and launch flows. The review considered data
preservation, duplicate handling, untrusted input, asynchronous transfer state
and the documented Raycast fields. No further material findings remained in
the reviewed source after the fixes below.

## Findings resolved

- **Launch argument injection:** A dash-prefixed imported target or application
  could be interpreted as an option by macOS `open`. Desktop launch now rejects
  dash-prefixed values and NUL before spawning the process. Import retains the
  literal value. Portable launch rejects an unsupported preferred application
  rather than silently ignoring it.
- **Ordinary Quicklink export and display:** Native desktop creation uses the
  target as a subtitle, so rejecting every subtitle prevented ordinary entries
  from being exported. Export now accepts a subtitle equal to the target while
  rejecting custom subtitles and tags. Import derives the subtitle from the
  target, preserving its visible display after a round trip; the JSON format
  does not distinguish an originally empty subtitle from that derived value.

The review is based on source inspection and the regression coverage supplied
by the implementation owners, not a native GUI run. The Linux acceptance uses
a simulated file chooser response; macOS native import/export GUI and Windows
native verification remain open. GitHub Actions Windows validation was blocked
by billing or spending limits, and the user chose to leave that gate open.
The [public reference](reference.md) documents Raycast's stated behavior but
does not establish native validation, exact matching, export serialization or
application and icon resolution. These need controlled reference acceptance
before claiming fidelity.
