# Raycast Root Search: length display

On 2026-11-15, the installed Raycast 2.12.1.0 on macOS was inspected with its existing preferences. The accessibility helper was compiled from `scripts/acceptance/native-ax.swift` using `swiftc`, and `open 'raycast://'` displayed the existing Raycast window. For each query, the helper set the `Search for apps or commands…` field using `native-ax 887 set 'Search for apps or commands…' QUERY`, then read that process's accessibility tree. The retained input row verifies the exact submitted value.

Only the matching input field and static text rows in the Calculator section (vertical coordinates 245 through 399 in this window) were saved. Unrelated search results were excluded. No screenshots were retained because unrelated rows were visible.

| Query | Displayed result | Labels |
| --- | --- | --- |
| `1 M` | `3 feet 3.3700787402 inches` | Meters → Feet |
| `1 m` | `3 feet 3.3700787402 inches` | Meters → Feet |
| `1 m to ft` | `3.280839895 feet` | Meters → Feet |

The explicit conversion is a control. These observations apply to this installation and its existing configuration; they do not establish how preferences affect the default display. No clipboard access, preference changes, or lock, suspend, or restart operations were performed.
