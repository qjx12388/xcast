#!/usr/bin/env python3
"""Replace generic Icon placeholders with public Lucide approximations.

The Raycast artwork is proprietary. This generator only reuses the bundled
lucide-static ISC assets or emits tiny public-domain text/shape SVGs.
"""
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[1] / "extensions/bridge/icons"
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

def main() -> None:
    files = {p.name for p in ROOT.glob("*.svg")}
    changed = 0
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
