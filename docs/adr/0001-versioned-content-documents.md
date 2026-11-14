# Version content documents before adding snippet metadata

Store tags and requested snippet keywords alongside entries, and transfer nonempty metadata inside a strict version-2 content envelope. Adding fields directly to the legacy Entry JSON would let older clients silently discard them; a nested envelope instead makes those clients reject an unsupported document, while metadata-free entries retain the legacy wire shape.

Private sync authenticates the document inside its existing encryption envelope; team sharing uses explicit v2 routes, with no metadata-stripping fallback. Older binaries opening an upgraded local profile remain unsupported: a wire envelope cannot protect local tables from code that predates them. Requested keywords survive conflicts independently of the unique active expansion registration, so duplicate keywords preserve content without making expansion ambiguous.
