#!/usr/bin/env python3
"""Replace generic Icon placeholders with public Lucide approximations.

The Raycast artwork is proprietary. This generator only reuses the bundled
lucide-static ISC assets or emits tiny public-domain text/shape SVGs.
"""
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[1] / "extensions/bridge/icons"
CONSTANTS = Path(__file__).resolve().parents[1] / "extensions/bridge/constants.mjs"
HELP = "circle-help"
KNOWN_HELP = {"question-mark-circle-16"}

ALIASES = {
    "raycast-logo-pos": "stars", "raycast-logo-neg": "stars",
    "crypto": "coins", "weights": "ruler", "rosette": "crown",
    "fountain-tip": "pencil", "wrist-watch": "stopwatch", "cricket-ball": "circle-dot",
    "tennis-ball": "circle-dot", "soccer-ball": "volleyball", "airpods": "headphones",
    "person-lines": "person", "medical-support": "heart",
    "speech-bubble-active": "envelope", "speech-bubble-important": "envelope",
    "livestream-01": "video", "livestream-disabled-01": "video",
    "quicklink": "link", "clear-formatting": "eraser",
    "plus-minus-divide-multiply": "calculator", "stacked-bars-1": "bar-chart",
    "stacked-bars-2": "bar-chart", "stacked-bars-3": "bar-chart", "stacked-bars-4": "bar-chart",
    "app-window-list": "app-window", "app-window-grid-2x2": "app-window",
    "app-window-grid-3x3": "app-window", "app-window-sidebar-left": "app-window",
    "app-window-sidebar-right": "app-window", "leaderboard": "trophy",
    "full-signal": "full-signal", "signal-0": "signal-0", "signal-1": "signal-1",
    "signal-2": "signal-2", "signal-3": "signal-3", "circle-progress": "circle-progress",
    "circle-progress-25": "circle-progress-25", "circle-progress-50": "circle-progress-50",
    "circle-progress-75": "circle-progress-75", "circle-progress-100": "circle-progress-100",
    "x-mark-circle-half-dash": "x-mark-circle-half-dash", "plus-top-right-square": "plus-square",
    "x-mark-top-right-square": "plus-square", "new-document": "blank-document",
    "save-document": "download", "delete-document": "delete-document", "blank-document": "blank-document",
    "number-list": "bullet-points", "short-paragraph": "align-left", "quote-block": "text",
    "quotation-marks": "text", "code-block": "code", "text-input": "text-cursor",
    "replace-one": "replace", "edit-shape": "pencil", "mask": "lock",
    "swatch": "eye-dropper", "tack": "pin", "tack-disabled": "tack-disabled", "pin-disabled": "pin-disabled",
    "new-folder": "folder", "remove-person": "remove-person", "two-people": "add-person",
    "female": "person", "male": "person", "mug": "coffee", "mug-steam": "coffee",
    "windsock": "wind", "humidity": "droplets", "temperature": "gauge",
    "torch": "flashlight", "waveform": "waves", "speaker-on": "volume-2",
    "speaker-off": "volume-off", "speaker-low": "volume-1", "speaker-high": "volume-2",
    "speaker-up": "volume-2", "speaker-down": "volume-1", "microphone-disabled": "mic-off",
    "battery-disabled": "battery-disabled", "wifi-disabled": "wifi-disabled", "bell-disabled": "bell-off",
    "lock-disabled": "lock-disabled", "lock-unlocked": "lock", "star-disabled": "star-disabled",
    "video-disabled": "video-disabled", "pause-filled": "pause", "play-filled": "play",
    "stop-filled": "stop-filled", "rewind-filled": "rewind", "forward-filled": "forward",
    "arrow-ne": "arrow-ne", "rotate-clockwise": "arrow-clockwise", "rotate-anti-clockwise": "arrow-counter-clockwise",
    "exclamationmark": "info-01", "exclamationmark-2": "info-01", "exclamationmark-3": "info-01",
    "important-01": "info-01", "warning": "triangle-alert", "xmark": "x",
    "x-mark-circle": "x-mark-circle", "x-mark-circle-filled": "x-mark-circle-filled", "plus-circle-filled": "plus-circle",
    "minus-circle-filled": "minus-circle", "arrow-up-circle-filled": "arrow-up-circle",
    "arrow-down-circle-filled": "arrow-down-circle", "arrow-left-circle-filled": "arrow-left-circle",
    "arrow-right-circle-filled": "arrow-right-circle", "chevron-left-small": "chevron-left",
    "chevron-right-small": "chevron-right", "chevron-up-small": "chevron-up", "chevron-down-small": "chevron-down",
    # @raycast/api 2.18.1 semantic aliases to existing bundled ISC Lucide icons.
    "app-window-active": "app-window", "archive": "box",
    "arrow-circle-clockwise": "arrow-clockwise", "arrow-circle-counterclockwise": "arrow-counter-clockwise",
    "arrow-right-sidebar": "app-window-sidebar-right", "bank": "building",
    "bed": "house", "cards-stacked": "layers", "docs-stacked": "layers",
    "earphones": "headphones", "find": "magnifying-glass", "globe-02": "globe-01", "globe-03": "globe-01",
    "important-02": "info-01", "important-03": "info-01", "info-02": "info-01",
    "lamp": "light-bulb", "lamp-2": "light-bulb", "livestream-02": "video",
    "macbook": "desktop", "medal": "trophy", "menu": "bullet-points",
    "menu-small": "bullet-points", "open-in-window": "app-window", "paint-roller": "brush",
    "pencil-square": "pencil", "plant": "leaf", "settings-slider": "filter",
    "shield-02": "shield-01", "shield-03": "shield-01", "shield-04": "shield-01",
    "signature": "pencil", "stars-square": "stars", "video-2": "video",
    "window-layout": "app-window",
}

def sport_svg(stem: str) -> str | None:
    """Draw sports/vehicle icons Lucide does not represent semantically."""
    common = 'xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#dce5f5" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"'
    if stem == "racket":
        return f'<svg {common}><ellipse cx="10" cy="8" rx="5" ry="6"/><path d="m13.5 12.5 6 6"/><path d="m16.5 15.5-2 2"/></svg>\n'
    if stem == "lorry":
        return f'<svg {common}><path d="M3 6h11v10H3z"/><path d="M14 10h4l3 3v3h-7z"/><circle cx="7" cy="18" r="2"/><circle cx="18" cy="18" r="2"/><path d="M14 13h6"/></svg>\n'
    if stem == "american-football":
        return f'<svg {common}><path d="M5.2 15.8C2.8 13.4 4.2 8.2 8.4 5.8s8.8-2.2 10.4.4c1.4 2.4-.4 6.2-4.2 8.6s-7 3.2-9.4 1z"/><path d="m9 8 6 5"/><path d="m11 7-2 2m4-1-2 2m4-1-2 2"/></svg>\n'
    window_positions = {
        "window-top-left": (4, 5, 7, 6), "window-top-center": (8.5, 5, 7, 6), "window-top-right": (13, 5, 7, 6),
        "window-middle-left": (4, 9, 7, 6), "window-center": (8.5, 9, 7, 6), "window-middle-right": (13, 9, 7, 6),
        "window-bottom-left": (4, 13, 7, 6), "window-bottom-center": (8.5, 13, 7, 6), "window-bottom-right": (13, 13, 7, 6),
    }
    if stem in window_positions:
        x, y, w, h = window_positions[stem]
        return f'<svg {common}><rect x="2" y="3" width="20" height="18" rx="2"/><rect x="{x}" y="{y}" width="{w}" height="{h}" rx="1" fill="#dce5f5" fill-opacity="0.35"/></svg>\n'
    custom_shapes = {
        "arrow-left-right": '<path d="m8 7-4 5 4 5"/><path d="m16 7 4 5-4 5"/><path d="M4 12h16"/>',
        "arrows-left-right": '<path d="m7 4-4 4 4 4"/><path d="M3 8h18"/><path d="m17 12 4 4-4 4"/><path d="M21 16H3"/>',
        "arrow-return": '<path d="m9 10-5 5 5 5"/><path d="M20 4v7a4 4 0 0 1-4 4H4"/>',
        "arrow-up-down": '<path d="m7 8 5-4 5 4"/><path d="m7 16 5 4 5-4"/><path d="M12 4v16"/>',
        "arrows-compress-width": '<path d="M4 12h5m0 0-3-3m3 3-3 3"/><path d="M20 12h-5m0 0 3-3m-3 3 3 3"/><path d="M12 4v16"/>',
        "arrows-expand-width": '<path d="M9 12H3m0 0 3-3m-3 3 3 3"/><path d="M15 12h6m0 0-3-3m3 3-3 3"/><path d="M12 4v16"/>',
        "avacado": '<path d="M12 3c-3.5 0-7 6-7 11a7 7 0 0 0 14 0c0-5-3.5-11-7-11Z"/><circle cx="12" cy="14" r="3"/>',
        "backpack": '<path d="M9 6V4a3 3 0 0 1 6 0v2"/><rect x="5" y="6" width="14" height="15" rx="3"/><path d="M9 13h6v4H9z"/>',
        "briefcase": '<rect x="3" y="7" width="18" height="13" rx="2"/><path d="M8 7V5a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2M3 13h18"/>',
        "luggage": '<rect x="6" y="6" width="12" height="14" rx="2"/><path d="M9 6V4a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2M10 10v6m4-6v6M8 20v1m8-1v1"/>',
        "barrier": '<rect x="3" y="7" width="18" height="6" rx="1"/><path d="m7 7 4 6m2-6 4 6M6 13v7m12-7v7"/>',
        "brain": '<path d="M9.5 4a3 3 0 0 0-3 3v.5A3 3 0 0 0 5 13a3 3 0 0 0 1.5 5.5A3 3 0 0 0 12 18V5a3 3 0 0 0-2.5-1Z"/><path d="M14.5 4a3 3 0 0 1 3 3v.5A3 3 0 0 1 19 13a3 3 0 0 1-1.5 5.5A3 3 0 0 1 12 18"/>',
        "branch": '<circle cx="6" cy="6" r="2"/><circle cx="6" cy="18" r="2"/><circle cx="18" cy="8" r="2"/><path d="M6 8v8M18 10c0 4-6 3-12 6"/>',
        "branched": '<circle cx="6" cy="6" r="2"/><circle cx="6" cy="18" r="2"/><circle cx="18" cy="8" r="2"/><circle cx="18" cy="18" r="2"/><path d="M6 8v8M8 6h8M8 18h8"/>',
        "branch-to-child": '<circle cx="6" cy="6" r="2"/><circle cx="18" cy="18" r="2"/><path d="M6 8v6a4 4 0 0 0 4 4h6"/><path d="m14 15 3 3-3 3"/>',
        "branch-to-parent": '<circle cx="18" cy="6" r="2"/><circle cx="6" cy="18" r="2"/><path d="M18 8v6a4 4 0 0 1-4 4H8"/><path d="m10 15-3 3 3 3"/>',
        "check-double": '<path d="m2 12 5 5L17 7"/><path d="m9 12 5 5 8-8"/>',
        "dashed-border": '<rect x="4" y="4" width="16" height="16" rx="2" stroke-dasharray="3 3"/>',
        "drag-handle": '<circle cx="9" cy="6" r="1"/><circle cx="15" cy="6" r="1"/><circle cx="9" cy="12" r="1"/><circle cx="15" cy="12" r="1"/><circle cx="9" cy="18" r="1"/><circle cx="15" cy="18" r="1"/>',
        "git-branch": '<circle cx="6" cy="6" r="2"/><circle cx="6" cy="18" r="2"/><circle cx="18" cy="8" r="2"/><path d="M6 8v8M18 10a6 6 0 0 1-6 6H8"/>',
        "hard-drive-x-mark": '<rect x="3" y="13" width="18" height="7" rx="2"/><path d="M5 13 7 5h10l2 8"/><path d="m10 7 4 4m0-4-4 4"/>',
        "lab-flask": '<path d="M9 3h6m-5 0v6l-5 9a2 2 0 0 0 1.7 3h10.6a2 2 0 0 0 1.7-3l-5-9V3"/>',
        "magnifying-glass-minus": '<circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5M8 11h6"/>',
        "magnifying-glass-plus": '<circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5M8 11h6m-3-3v6"/>',
        "paw": '<circle cx="7" cy="9" r="1.5"/><circle cx="12" cy="6.5" r="1.5"/><circle cx="17" cy="9" r="1.5"/><path d="M12 12c-3 0-5 2.5-5 5a2.5 2.5 0 0 0 3.5 2.3l1.5-.8 1.5.8A2.5 2.5 0 0 0 17 17c0-2.5-2-5-5-5Z"/>',
        "pizza-slice": '<path d="M12 3 4 20h16L12 3Z"/><circle cx="12" cy="12" r="1"/><circle cx="10" cy="16" r="1"/><circle cx="14" cy="16" r="1"/>',
        "pointer": '<path d="m5 3 14 9-6 1.5L9.5 20 5 3Z"/>',
        "popcorn": '<path d="M6 10h12l-1.5 10h-9L6 10Z"/><path d="M8 10a2.5 2.5 0 0 1 2.2-3.5 2.8 2.8 0 0 1 3.6 0A2.5 2.5 0 0 1 16 10"/>',
        "robot": '<rect x="5" y="7" width="14" height="12" rx="2"/><path d="M12 3v4M9 12h.01M15 12h.01M9 16h6M3 13h2m14 0h2"/>',
        "signal-1-3": '<path d="M6 18v-4"/><path d="M12 18v-8" stroke-opacity=".25"/><path d="M18 18V6" stroke-opacity=".25"/>',
        "signal-2-3": '<path d="M6 18v-4M12 18v-8"/><path d="M18 18V6" stroke-opacity=".25"/>',
        "signal-3-3": '<path d="M6 18v-4M12 18v-8M18 18V6"/>',
        "star-filled": '<polygon points="12 2 15.1 8.3 22 9.3 17 14.1 18.2 21 12 17.8 5.8 21 7 14.1 2 9.3 8.9 8.3 12 2" fill="#dce5f5"/>',
        "stethoscope": '<path d="M6 4v5a4 4 0 0 0 8 0V4M10 13v2a5 5 0 0 0 10 0v-2"/><circle cx="20" cy="11" r="2"/>',
        "test-tube": '<path d="M9 3h6m-4 0v14a2 2 0 1 0 4 0V3M11 11h4"/>',
        "traffic-cone": '<path d="M10 4h4l5 15H5L10 4Z"/><path d="M3 19h18M7.5 12h9"/>',
        "wind-0": '<path d="M4 12h10"/>',
        "wind-1": '<path d="M4 9h10a2 2 0 1 0-2-2M4 14h12"/>',
        "wind-2": '<path d="M4 8h12a2 2 0 1 0-2-2M4 12h15a2 2 0 1 1-2 2M4 16h9"/>',
        "wrench": '<path d="M14.7 6.3a4 4 0 0 0-5.4 5.4L4 17l3 3 5.3-5.3a4 4 0 0 0 5.4-5.4l-2.6 2.6-2.8-2.8 2.4-2.8Z"/>',
        "wrench-disabled": '<path d="M14.7 6.3a4 4 0 0 0-5.4 5.4L4 17l3 3 5.3-5.3a4 4 0 0 0 5.4-5.4l-2.6 2.6-2.8-2.8 2.4-2.8Z"/><path d="m3 3 18 18"/>',
    }
    if stem in custom_shapes:
        return f'<svg {common}>{custom_shapes[stem]}</svg>\n'
    return None

def number_svg(value: str) -> str:
    return f'''<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#dce5f5" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><text x="12" y="16" text-anchor="middle" font-size="9" font-family="sans-serif" fill="#dce5f5" stroke="none">{int(value):02d}</text></svg>\n'''

def progress_svg(percent: int) -> str:
    # Public-domain geometry matching the semantic progress value; no Raycast artwork.
    if percent >= 100:
        return '<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#dce5f5" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path d="m8 12 2.5 2.5L16 9"/></svg>\n'
    angle = percent * 3.6 - 90
    import math
    x = 12 + 9 * math.cos(math.radians(angle))
    y = 12 + 9 * math.sin(math.radians(angle))
    large = 1 if percent > 50 else 0
    return f'<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#dce5f5" stroke-width="2" stroke-linecap="round"><circle cx="12" cy="12" r="9" stroke-opacity=".25"/><path d="M12 3 A9 9 0 {large} 1 {x:.3f} {y:.3f}"/></svg>\n'

def lucide_target(stem: str, files: set[str]) -> Path | None:
    base = stem.removesuffix("-16")
    if re.fullmatch(r"number-\d+", base):
        return None
    candidates = [ALIASES.get(base), base]
    for suffix in ("-filled", "-disabled", "-small"):
        if base.endswith(suffix): candidates.append(base.removesuffix(suffix))
    for candidate in candidates:
        if not candidate: continue
        name = f"{candidate}-16.svg"
        if name in files and HELP not in (ROOT / name).read_text(errors="ignore"):
            return ROOT / name
    return None

def icon_values_from_constants() -> set[str]:
    text = CONSTANTS.read_text()
    match = re.search(r"export const Icon = Object\.freeze\(\{([\s\S]*?)\n\}\);", text)
    if not match:
        raise RuntimeError("Icon enum not found in constants.mjs")
    return set(re.findall(r":\s*'([^']+)'", match.group(1)))

def main() -> None:
    files = {p.name for p in ROOT.glob("*.svg")}
    changed = 0
    for value in sorted(icon_values_from_constants()):
        path = ROOT / f"{value}.svg"
        if path.exists():
            continue
        stem = value
        base = stem.removesuffix("-16")
        custom = sport_svg(base)
        target = lucide_target(stem, files) if custom is None else None
        if target is None and custom is None:
            raise RuntimeError(f"no public semantic mapping for missing icon {stem}; add an explicit alias or SVG")
        path.write_text(custom or target.read_text())
        files.add(path.name)
        changed += 1
    for path in ROOT.glob("*.svg"):
        numeric = re.fullmatch(r"number-(\d+)-16", path.stem)
        progress = re.fullmatch(r"circle-progress(?:-(25|50|75|100))?-16", path.stem)
        custom = sport_svg(path.stem.removesuffix("-16")) if not numeric and not progress else None
        if HELP not in path.read_text(errors="ignore") and path.stem not in KNOWN_HELP and not numeric and not progress and custom is None:
            continue
        if path.stem in KNOWN_HELP and not numeric and not progress:
            continue
        stem = path.stem
        custom = sport_svg(stem.removesuffix("-16")) if not numeric and not progress else None
        target = lucide_target(stem, files) if custom is None and not numeric and not progress else None
        if target is None and custom is None and not numeric and not progress:
            raise RuntimeError(f"no public semantic mapping for {stem}; add an explicit alias or SVG")
        content = number_svg(numeric.group(1)) if numeric else progress_svg(int(progress.group(1) or 0)) if progress else custom or target.read_text()
        path.write_text(content)
        changed += 1
    remaining = [path for path in ROOT.glob("*.svg") if HELP in path.read_text(errors="ignore") and path.stem not in KNOWN_HELP]
    if remaining:
        raise RuntimeError(f"unresolved icon placeholders: {len(remaining)}")
    print(f"replaced {changed} generic placeholders")

if __name__ == "__main__":
    main()
