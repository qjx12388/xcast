import AppKit
import ApplicationServices
import Foundation

// Spaces are not exposed by a public AppKit API.  Resolve the small subset of
// the CoreGraphics Space API we need at runtime so older macOS versions can
// safely fall back to the screen-based desktop model.  Extensions never get
// this connection or the private identifiers; they only see opaque IDs.
@_silgen_name("xcast_move_window_to_space")
private func moveWindowToSpace(_ window: UInt32, _ space: UInt64) -> Int32

private typealias MainConnection = @convention(c) () -> UInt32
private typealias CopySpaces = @convention(c) (UInt32) -> Unmanaged<CFArray>?
// CGSGetWindowWorkspace has an unstable ABI (on current systems it is an
// out-parameter API, not the two-argument UInt64 function).  Use the
// SkyLight/CGS copy API instead.  Its published reverse-engineered ABI is
// SLSCopySpacesForWindows(connection, selector, window_list), where selector
// 7 is kCGSAllSpacesMask (the same symbol is exported as CGS* on some hosts).
private typealias CopySpacesForWindows = @convention(c) (UInt32, UInt32, CFArray) -> Unmanaged<CFArray>?

private struct SpacesAPI {
    let connection: UInt32
    let spaces: [[String: Any]]
    let spacesForWindow: CopySpacesForWindows?
}

private func spacesAPI() -> SpacesAPI? {
    guard let handle = dlopen("/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics", RTLD_LAZY),
          let mainSymbol = dlsym(handle, "CGSMainConnectionID"),
          let copySymbol = dlsym(handle, "CGSCopyManagedDisplaySpaces") else { return nil }
    let main = unsafeBitCast(mainSymbol, to: MainConnection.self)
    let copy = unsafeBitCast(copySymbol, to: CopySpaces.self)
    let connection = main()
    guard let unmanaged = copy(connection) else { return nil }
    let displays = unmanaged.takeRetainedValue() as NSArray
    var result: [[String: Any]] = []
    for display in displays {
        guard let display = display as? [String: Any],
              let entries = display["Spaces"] as? [[String: Any]] else { continue }
        let displayID = display["Display Identifier"] as? String ?? ""
        let current = (display["Current Space"] as? [String: Any])?["ManagedSpaceID"] as? NSNumber
        for entry in entries {
            guard let id = (entry["ManagedSpaceID"] as? NSNumber)?.uint64Value else { continue }
            let type = (entry["type"] as? NSNumber)?.intValue ?? -1
            result.append(["id": id, "display": displayID, "active": current?.uint64Value == id, "type": type])
        }
    }
    let windowSymbol = dlsym(handle, "SLSCopySpacesForWindows") ?? dlsym(handle, "CGSCopySpacesForWindows")
    let window = windowSymbol.map { unsafeBitCast($0, to: CopySpacesForWindows.self) }
    return SpacesAPI(connection: connection, spaces: result, spacesForWindow: window)
}

private func spaceIDs(for window: UInt32, api: SpacesAPI) -> [UInt64] {
    guard let copy = api.spacesForWindow else { return [] }
    let windows = NSArray(array: [NSNumber(value: window)]) as CFArray
    guard let raw = copy(api.connection, 7, windows)?.takeRetainedValue() as? NSArray else { return [] }
    return raw.compactMap { value in
        if let number = value as? NSNumber { return number.uint64Value }
        if let dictionary = value as? [String: Any], let id = dictionary["ManagedSpaceID"] as? NSNumber { return id.uint64Value }
        return nil
    }
}

private func displayIdentifier(for screen: NSScreen) -> String? {
    guard let number = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber else { return nil }
    guard let uuid = CGDisplayCreateUUIDFromDisplayID(CGDirectDisplayID(number.uint32Value)) else { return nil }
    let bytes = CFUUIDGetUUIDBytes(uuid.takeUnretainedValue())
    return UUID(uuid: (bytes.byte0, bytes.byte1, bytes.byte2, bytes.byte3,
                       bytes.byte4, bytes.byte5, bytes.byte6, bytes.byte7,
                       bytes.byte8, bytes.byte9, bytes.byte10, bytes.byte11,
                       bytes.byte12, bytes.byte13, bytes.byte14, bytes.byte15)).uuidString
}

private func screenIndex(for frame: CGRect, in screens: [CGRect]) -> Int? {
    let areas = screens.map { screen -> CGFloat in
        let overlap = screen.intersection(frame)
        return overlap.isNull ? 0 : overlap.width * overlap.height
    }
    guard let index = areas.indices.max(by: { areas[$0] < areas[$1] }), areas[index] > 0 else { return nil }
    return index
}

private func screen(for frame: CGRect) -> NSScreen? {
    // AX and CGDisplayBounds both use global top-left coordinates, including negative origins.
    let screens = NSScreen.screens
    let frames = screens.map { screen -> CGRect in
        let id = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as! NSNumber
        return CGDisplayBounds(id.uint32Value)
    }
    return screenIndex(for: frame, in: frames).map { screens[$0] }
}

private func onscreenMenuBarFrames() -> [CGRect] {
    let menuBarLayer = Int(CGWindowLevelForKey(.mainMenuWindow))
    guard let entries = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] else {
        return []
    }
    return entries.compactMap { entry -> CGRect? in
        guard (entry[kCGWindowLayer as String] as? Int) == menuBarLayer,
              (entry[kCGWindowOwnerName as String] as? String) == "Window Server",
              (entry[kCGWindowName as String] as? String) == "Menubar",
              let boundsDict = entry[kCGWindowBounds as String] as? NSDictionary,
              let rect = CGRect(dictionaryRepresentation: boundsDict),
              rect.height >= 16, rect.height <= 120 else {
            return nil
        }
        return rect
    }
}

private func visibleDisplayFrame(
    displayBounds: CGRect,
    screenFrame: CGRect,
    visibleFrame: CGRect,
    menuBarFrames: [CGRect] = []
) -> CGRect {
    let leftInset = visibleFrame.minX - screenFrame.minX
    let screenTopInset = screenFrame.maxY - visibleFrame.maxY
    let visibleBottom = displayBounds.minY + screenTopInset + visibleFrame.height
    let menuBarTopInset = menuBarFrames.compactMap { bar -> CGFloat? in
        guard abs(bar.minY - displayBounds.minY) <= 1,
              bar.height >= 16, bar.height <= 120 else {
            return nil
        }
        let intersection = bar.intersection(displayBounds)
        guard !intersection.isNull, intersection.width >= displayBounds.width * 0.5 else {
            return nil
        }
        return bar.height
    }.max() ?? 0
    let topInset = max(screenTopInset, menuBarTopInset)
    let topY = displayBounds.minY + topInset
    return CGRect(
        x: displayBounds.minX + leftInset,
        y: topY,
        width: visibleFrame.width,
        height: max(1, visibleBottom - topY)
    )
}

private func visibleDisplayFrame(for screen: NSScreen, menuBarFrames: [CGRect] = []) -> CGRect {
    guard let id = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber else {
        return screen.visibleFrame
    }
    return visibleDisplayFrame(
        displayBounds: CGDisplayBounds(id.uint32Value),
        screenFrame: screen.frame,
        visibleFrame: screen.visibleFrame,
        menuBarFrames: menuBarFrames
    )
}

private func spaceID(for window: UInt32) -> String? {
    guard let api = spacesAPI(), let id = spaceIDs(for: window, api: api).first, id != 0 else { return nil }
    return "space:\(id)"
}

private let axMessagingTimeoutSeconds: Float = 1.5

private typealias AXUIElementGetWindowFunc = @convention(c) (AXUIElement, UnsafeMutablePointer<CGWindowID>) -> AXError

private let axUIElementGetWindow: AXUIElementGetWindowFunc? = {
    // RTLD_DEFAULT is ((void *)-2) on Darwin; fall back to loading ApplicationServices directly.
    let rtldDefault = UnsafeMutableRawPointer(bitPattern: -2)
    let symbol = dlsym(rtldDefault, "_AXUIElementGetWindow")
        ?? dlopen("/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices", RTLD_LAZY)
            .flatMap { dlsym($0, "_AXUIElementGetWindow") }
    return symbol.map { unsafeBitCast($0, to: AXUIElementGetWindowFunc.self) }
}()

private func axWindowID(_ element: AXUIElement) -> CGWindowID? {
    guard let fn = axUIElementGetWindow else { return nil }
    var windowID: CGWindowID = 0
    guard fn(element, &windowID) == .success, windowID != 0 else { return nil }
    return windowID
}

private func requireAccessibilityPermission() throws {
    guard AXIsProcessTrusted() else {
        throw NSError(domain: "XCast", code: 20, userInfo: [NSLocalizedDescriptionKey: "Accessibility permission is required"])
    }
}

@discardableResult
private func configureAXTimeout(_ element: AXUIElement, seconds: Float = axMessagingTimeoutSeconds) -> AXUIElement {
    _ = AXUIElementSetMessagingTimeout(element, seconds)
    return element
}

func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success ? value : nil
}

func point(_ element: AXUIElement) -> CGPoint? {
    guard let raw = attribute(element, kAXPositionAttribute as String), CFGetTypeID(raw) == AXValueGetTypeID() else { return nil }
    let value = raw as! AXValue
    var result = CGPoint.zero
    return AXValueGetValue(value, .cgPoint, &result) ? result : nil
}

func size(_ element: AXUIElement) -> CGSize? {
    guard let raw = attribute(element, kAXSizeAttribute as String), CFGetTypeID(raw) == AXValueGetTypeID() else { return nil }
    let value = raw as! AXValue
    var result = CGSize.zero
    return AXValueGetValue(value, .cgSize, &result) ? result : nil
}

func visibleWindows() -> [[String: Any]] {
    (CGWindowListCopyWindowInfo([.optionAll, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? [])
        .filter { ($0[kCGWindowLayer as String] as? Int) == 0 }
}

private struct AXWindowCandidate {
    let index: Int
    let windowID: CGWindowID?
    let bounds: CGRect?
    let title: String?
}

private func matchWindowCandidate(
    targetWindowID: CGWindowID?,
    targetBounds: CGRect?,
    targetTitle: String?,
    candidates: [AXWindowCandidate],
    claimedIndices: inout Set<Int>
) -> Int? {
    // 1. Exact CGWindowID match via _AXUIElementGetWindow (disambiguates overlapping same-app windows).
    if let targetID = targetWindowID, targetID != 0 {
        if let exact = candidates.first(where: { !claimedIndices.contains($0.index) && $0.windowID == targetID }) {
            claimedIndices.insert(exact.index)
            return exact.index
        }
    }

    // 2. Deterministic fallback when _AXUIElementGetWindow is unavailable or failed for an element:
    // match unclaimed elements (without a conflicting known CGWindowID) by bounds + title.
    guard let bounds = targetBounds else { return nil }
    let boundsMatches = candidates.filter { candidate in
        guard !claimedIndices.contains(candidate.index) else { return false }
        if let targetID = targetWindowID, targetID != 0,
           let candidateID = candidate.windowID, candidateID != 0,
           candidateID != targetID {
            return false
        }
        guard let rect = candidate.bounds else { return false }
        return abs(rect.minX - bounds.minX) < 16 && abs(rect.minY - bounds.minY) < 16 &&
            abs(rect.width - bounds.width) < 16 && abs(rect.height - bounds.height) < 16
    }
    guard !boundsMatches.isEmpty else { return nil }

    let trimmedTargetTitle = targetTitle?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    let titleMatches: [AXWindowCandidate]
    if !trimmedTargetTitle.isEmpty {
        let exactTitle = boundsMatches.filter {
            ($0.title?.trimmingCharacters(in: .whitespacesAndNewlines) ?? "") == trimmedTargetTitle
        }
        titleMatches = exactTitle.isEmpty ? boundsMatches : exactTitle
    } else {
        titleMatches = boundsMatches
    }

    let best = titleMatches.min { lhs, rhs in
        guard let lr = lhs.bounds, let rr = rhs.bounds else { return lhs.index < rhs.index }
        let lDist = abs(lr.minX - bounds.minX) + abs(lr.minY - bounds.minY) +
            abs(lr.width - bounds.width) + abs(lr.height - bounds.height)
        let rDist = abs(rr.minX - bounds.minX) + abs(rr.minY - bounds.minY) +
            abs(rr.width - bounds.width) + abs(rr.height - bounds.height)
        if abs(lDist - rDist) > 0.01 { return lDist < rDist }
        return lhs.index < rhs.index
    }
    guard let matched = best else { return nil }
    claimedIndices.insert(matched.index)
    return matched.index
}

private struct ProcessAXWindows {
    let elements: [AXUIElement]
    let windowIDs: [CGWindowID?]
    var fallbackCandidates: [AXWindowCandidate]?
    var claimedIndices: Set<Int> = []

    init(elements: [AXUIElement]) {
        self.elements = elements
        self.windowIDs = elements.map { element in
            configureAXTimeout(element)
            return axWindowID(element)
        }
    }

    mutating func candidates() -> [AXWindowCandidate] {
        if let cached = fallbackCandidates { return cached }
        let built = elements.enumerated().map { index, element -> AXWindowCandidate in
            let rect: CGRect? = {
                guard let origin = point(element), let dimensions = size(element) else { return nil }
                return CGRect(origin: origin, size: dimensions)
            }()
            let title = attribute(element, kAXTitleAttribute as String) as? String
            return AXWindowCandidate(index: index, windowID: windowIDs[index], bounds: rect, title: title)
        }
        fallbackCandidates = built
        return built
    }

    mutating func matchIndex(for window: [String: Any], targetWindowID: CGWindowID? = nil) -> Int? {
        let resolvedID = targetWindowID ?? (window[kCGWindowNumber as String] as? NSNumber)?.uint32Value
        if let targetID = resolvedID, targetID != 0 {
            if let exact = windowIDs.indices.first(where: { !claimedIndices.contains($0) && windowIDs[$0] == targetID }) {
                return exact
            }
            // If every AX element exposed a valid CGWindowID and none matched, avoid costly fallback IPC.
            if !windowIDs.isEmpty && windowIDs.allSatisfy({ $0 != nil }) {
                return nil
            }
        }
        let bounds = (window[kCGWindowBounds as String] as? NSDictionary).flatMap { CGRect(dictionaryRepresentation: $0) }
        let title = window[kCGWindowName as String] as? String
        var tentative = claimedIndices
        return matchWindowCandidate(
            targetWindowID: resolvedID,
            targetBounds: bounds,
            targetTitle: title,
            candidates: candidates(),
            claimedIndices: &tentative
        )
    }
}

func matchingElement(_ window: [String: Any], targetWindowID: CGWindowID? = nil, in process: AXUIElement) -> AXUIElement? {
    configureAXTimeout(process)
    guard let elements = attribute(process, kAXWindowsAttribute as String) as? [AXUIElement] else { return nil }
    var cache = ProcessAXWindows(elements: elements)
    guard let index = cache.matchIndex(for: window, targetWindowID: targetWindowID) else { return nil }
    return cache.elements[index]
}

func settable(_ element: AXUIElement, _ name: String) -> Bool {
    var allowed = DarwinBoolean(false)
    return AXUIElementIsAttributeSettable(element, name as CFString, &allowed) == .success && allowed.boolValue
}

private let rejectedWindowSubroles: Set<String> = [
    "AXUnknown",
    "AXHelpTag",
    "AXSystemFloatingWindow",
    "AXDesktop",
]

private func isManageableWindowElement(role: String?, subrole: String?, minimized: Bool) -> Bool {
    if minimized || role != (kAXWindowRole as String) {
        return false
    }
    if let subrole = subrole, !subrole.isEmpty, rejectedWindowSubroles.contains(subrole) {
        return false
    }
    return true
}

private func resolveWindowDesktopID(
    windowSpaceIDs: [UInt64],
    activeSpacesForScreen: [UInt64],
    fallbackScreenID: String,
    hasSpaceAPI: Bool
) -> String? {
    if hasSpaceAPI {
        let validSpaces = windowSpaceIDs.filter { $0 != 0 }
        if !activeSpacesForScreen.isEmpty {
            if let activeID = validSpaces.first(where: { activeSpacesForScreen.contains($0) }) {
                return "space:\(activeID)"
            }
            if !validSpaces.isEmpty {
                return nil
            }
        } else if let first = validSpaces.first {
            return "space:\(first)"
        }
    }
    return "screen:\(fallbackScreenID)"
}

private func preMoveShrinkSize(current: CGSize, target: CGSize) -> CGSize? {
    let nextWidth = min(current.width, target.width)
    let nextHeight = min(current.height, target.height)
    guard nextWidth < current.width - 1 || nextHeight < current.height - 1 else {
        return nil
    }
    return CGSize(width: nextWidth, height: nextHeight)
}

private func shouldAcceptClampedSettled(
    retryCount: Int,
    elapsed: TimeInterval,
    stableCount: Int,
    onTargetDisplay: Bool
) -> Bool {
    retryCount >= 2 && elapsed >= 0.32 && stableCount >= 4 && onTargetDisplay
}

private func preferredActiveIndex(
    windows: [[String: Any]],
    preferredPID: Int32,
    focusedWindowID: CGWindowID?,
    mainWindowID: CGWindowID?
) -> Int? {
    guard preferredPID > 0 else { return nil }
    let prefix = "\(preferredPID):"
    let matching = windows.indices.filter { idx in
        (windows[idx]["id"] as? String)?.hasPrefix(prefix) == true
    }
    guard !matching.isEmpty else { return nil }
    if let focused = focusedWindowID, focused != 0 {
        let expected = "\(preferredPID):\(focused)"
        if let idx = matching.first(where: { (windows[$0]["id"] as? String) == expected }) {
            return idx
        }
    }
    if let main = mainWindowID, main != 0 {
        let expected = "\(preferredPID):\(main)"
        if let idx = matching.first(where: { (windows[$0]["id"] as? String) == expected }) {
            return idx
        }
    }
    return matching[0]
}

private func windows(
    limit: Int? = nil,
    spaceAPI providedSpaceAPI: SpacesAPI? = nil,
    preferredActivePID: Int32? = nil
) -> [[String: Any]] {
    var result: [[String: Any]] = []
    let hostPID = Int32(CommandLine.arguments.count > 2 ? CommandLine.arguments[2] : "") ?? 0
    let selfPID = ProcessInfo.processInfo.processIdentifier
    let effectivePreferredPID: Int32? = {
        guard let pid = preferredActivePID, pid > 0, pid != hostPID, pid != selfPID else {
            return nil
        }
        return pid
    }()
    let visible = visibleWindows()
    let spaceAPI = providedSpaceAPI ?? spacesAPI()
    let activeSpacesByDisplay = Dictionary(grouping: spaceAPI?.spaces ?? [], by: { $0["display"] as? String ?? "" })
        .mapValues { $0.compactMap { ($0["active"] as? Bool) == true ? $0["id"] as? UInt64 : nil } }
    let applications = Dictionary(uniqueKeysWithValues: NSWorkspace.shared.runningApplications.map { ($0.processIdentifier, $0) })
    var axCacheByPID: [Int32: ProcessAXWindows] = [:]
    for window in visible {
        guard let pid = (window[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value,
              pid != hostPID, pid != selfPID,
              let number = window[kCGWindowNumber as String] as? NSNumber,
              let app = applications[pid], app.activationPolicy == .regular, !app.isHidden else { continue }
        if axCacheByPID[pid] == nil {
            let process = configureAXTimeout(AXUIElementCreateApplication(app.processIdentifier))
            let elements = attribute(process, kAXWindowsAttribute as String) as? [AXUIElement] ?? []
            axCacheByPID[pid] = ProcessAXWindows(elements: elements)
        }
        guard var processWindows = axCacheByPID[pid],
              let matchedIndex = processWindows.matchIndex(for: window, targetWindowID: number.uint32Value) else { continue }
        let element = processWindows.elements[matchedIndex]
        axCacheByPID[pid] = processWindows
        let role = attribute(element, kAXRoleAttribute as String) as? String
        let subrole = attribute(element, kAXSubroleAttribute as String) as? String
        let minimized = (attribute(element, kAXMinimizedAttribute as String) as? Bool) == true
        guard isManageableWindowElement(role: role, subrole: subrole, minimized: minimized) else { continue }
        guard let origin = point(element), let dimensions = size(element), dimensions.width > 0, dimensions.height > 0 else { continue }
        let frame = CGRect(origin: origin, size: dimensions)
        guard let screen = screen(for: frame) else { continue }
        let title = attribute(element, kAXTitleAttribute as String) as? String ?? ""
        let path = app.bundleURL?.path ?? ""
        let fullScreen = attribute(element, "AXFullScreen") as? Bool == true
        let screenID = (screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.stringValue ?? "0"
        let activeSpacesForScreen = activeSpacesByDisplay[displayIdentifier(for: screen) ?? ""] ?? []
        let winSpaces = spaceAPI.map { spaceIDs(for: number.uint32Value, api: $0) } ?? []
        guard let desktopID = resolveWindowDesktopID(
            windowSpaceIDs: winSpaces,
            activeSpacesForScreen: activeSpacesForScreen,
            fallbackScreenID: screenID,
            hasSpaceAPI: spaceAPI != nil
        ) else { continue }
        axCacheByPID[pid]?.claimedIndices.insert(matchedIndex)
        result.append([
            "id": "\(app.processIdentifier):\(number)",
            "active": result.isEmpty,
            "bounds": fullScreen ? "fullscreen" : ["position": ["x": origin.x, "y": origin.y], "size": ["width": dimensions.width, "height": dimensions.height]] as Any,
            "desktopId": desktopID,
            "positionable": settable(element, kAXPositionAttribute as String),
            "resizable": settable(element, kAXSizeAttribute as String),
            "fullScreenSettable": settable(element, "AXFullScreen"),
            "application": ["name": app.localizedName ?? "", "path": path, "bundleId": app.bundleIdentifier ?? ""],
            "title": title,
        ])
        if effectivePreferredPID == nil, let limit = limit, result.count >= limit {
            break
        }
    }
    if let preferredPID = effectivePreferredPID, !result.isEmpty {
        let axApp = configureAXTimeout(AXUIElementCreateApplication(preferredPID))
        let focusedWinID: CGWindowID? = {
            guard let raw = attribute(axApp, kAXFocusedWindowAttribute as String),
                  CFGetTypeID(raw) == AXUIElementGetTypeID() else { return nil }
            return axWindowID(raw as! AXUIElement)
        }()
        let mainWinID: CGWindowID? = {
            guard let raw = attribute(axApp, kAXMainWindowAttribute as String),
                  CFGetTypeID(raw) == AXUIElementGetTypeID() else { return nil }
            return axWindowID(raw as! AXUIElement)
        }()
        if let idx = preferredActiveIndex(
            windows: result,
            preferredPID: preferredPID,
            focusedWindowID: focusedWinID,
            mainWindowID: mainWinID
        ), idx != 0 {
            let promoted = result.remove(at: idx)
            result.insert(promoted, at: 0)
            for i in result.indices {
                result[i]["active"] = (i == 0)
            }
        }
        if let limit = limit, result.count > limit {
            result = Array(result.prefix(limit))
        }
    }
    return result
}

private func desktops(precomputedWindows: [[String: Any]]? = nil, spaceAPI providedSpaceAPI: SpacesAPI? = nil) -> [[String: Any]] {
    let menuBars = onscreenMenuBarFrames()
    if let api = providedSpaceAPI ?? spacesAPI(), !api.spaces.isEmpty {
        return api.spaces.map { space -> [String: Any] in
            let id = (space["id"] as? UInt64) ?? 0
            let displayID = space["display"] as? String ?? ""
            let screen = NSScreen.screens.first(where: { displayIdentifier(for: $0) == displayID }) ?? NSScreen.screens.first
            let spaceType = (space["type"] as? Int) == 4 ? "fullscreen" : "user"
            let frame = screen.map { visibleDisplayFrame(for: $0, menuBarFrames: menuBars) } ?? .zero
            return ["id": "space:\(id)", "screenId": space["display"] as? String ?? "",
                    "active": space["active"] as? Bool ?? false,
                    "size": ["width": screen?.frame.width ?? 0, "height": screen?.frame.height ?? 0],
                    "frame": ["x": frame.minX, "y": frame.minY, "width": frame.width, "height": frame.height],
                    "type": spaceType]
        }
    }
    let wins = precomputedWindows ?? (AXIsProcessTrusted() ? windows() : [])
    let fullscreenScreens = Set(wins.compactMap { window -> String? in
        window["bounds"] as? String == "fullscreen" ? window["desktopId"] as? String : nil
    })
    return NSScreen.screens.map { screen -> [String: Any] in
        let screenID = (screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.stringValue ?? "0"
        let frame = visibleDisplayFrame(for: screen, menuBarFrames: menuBars)
        return ["id": "screen:\(screenID)", "screenId": screenID, "active": true,
                "size": ["width": screen.frame.width, "height": screen.frame.height],
                "frame": ["x": frame.minX, "y": frame.minY, "width": frame.width, "height": frame.height],
                "type": fullscreenScreens.contains("screen:\(screenID)") ? "fullscreen" : "user"]
    }
}

private func hasBoundsChanges(_ bounds: Any?) -> Bool {
    guard let fields = bounds as? [String: Any] else { return bounds != nil }
    return ["position", "size"].contains { !(fields[$0] as? [String: Any] ?? [:]).isEmpty }
}

private func geometryMatches(_ actual: CGRect, _ requested: CGRect,
                             fields: Set<String> = ["x", "y", "width", "height"]) -> Bool {
    return (!fields.contains("x") || abs(actual.minX - requested.minX) <= 2) &&
        (!fields.contains("y") || abs(actual.minY - requested.minY) <= 2) &&
        (!fields.contains("width") || abs(actual.width - requested.width) <= 2) &&
        (!fields.contains("height") || abs(actual.height - requested.height) <= 2)
}

private func targetWindow(_ request: [String: Any]) throws -> (pid: Int32, number: UInt32, app: NSRunningApplication, window: [String: Any]) {
    try requireAccessibilityPermission()
    guard let id = request["id"] as? String,
          let parts = id.split(separator: ":").map(String.init) as [String]?,
          parts.count == 2, let pid = Int32(parts[0]), let number = UInt32(parts[1]),
          pid != ProcessInfo.processInfo.processIdentifier,
          pid != Int32(CommandLine.arguments[2]) else { throw NSError(domain: "XCast", code: 1, userInfo: [NSLocalizedDescriptionKey: "invalid window id"]) }
    guard let app = NSRunningApplication(processIdentifier: pid),
          app.activationPolicy == .regular else {
        throw NSError(domain: "XCast", code: 2, userInfo: [NSLocalizedDescriptionKey: "window does not belong to a regular application"])
    }
    guard let window = visibleWindows().first(where: {
        ($0[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == pid &&
            ($0[kCGWindowNumber as String] as? NSNumber)?.uint32Value == number
    }) else {
        throw NSError(domain: "XCast", code: 2, userInfo: [NSLocalizedDescriptionKey: "window no longer exists"])
    }
    return (pid, number, app, window)
}

private func shouldSkipSpaceMoveForActiveCrossDisplay(
    targetSpaceID: UInt64,
    currentSpaceIDs: [UInt64],
    fallbackCurrentDisplay: String?,
    spaces: [[String: Any]],
    bounds: Any?
) -> Bool {
    guard bounds is [String: Any], hasBoundsChanges(bounds) else { return false }
    guard let targetSpace = spaces.first(where: { ($0["id"] as? UInt64) == targetSpaceID }),
          (targetSpace["active"] as? Bool) == true,
          (targetSpace["type"] as? Int) == 0,
          let targetDisplay = targetSpace["display"] as? String,
          !targetDisplay.isEmpty else { return false }
    let currentSet = Set(currentSpaceIDs)
    let knownCurrentSpaces = spaces.filter { space in
        guard let id = space["id"] as? UInt64 else { return false }
        return currentSet.contains(id)
    }
    var currentDisplays: Set<String>
    if !knownCurrentSpaces.isEmpty {
        guard knownCurrentSpaces.contains(where: { ($0["active"] as? Bool) == true }) else {
            return false
        }
        currentDisplays = Set(knownCurrentSpaces.compactMap { space -> String? in
            guard let display = space["display"] as? String, !display.isEmpty else { return nil }
            return display
        })
    } else if let fallback = fallbackCurrentDisplay, !fallback.isEmpty {
        currentDisplays = [fallback]
    } else {
        return false
    }
    guard !currentDisplays.isEmpty else { return false }
    return !currentDisplays.contains(targetDisplay)
}

private func frameMatchesWithinTolerance(_ a: CGRect, _ b: CGRect, tolerance: CGFloat) -> Bool {
    abs(a.minX - b.minX) <= tolerance &&
        abs(a.minY - b.minY) <= tolerance &&
        abs(a.width - b.width) <= tolerance &&
        abs(a.height - b.height) <= tolerance
}

private func resolveAllowAppClamping(operation: String, request: [String: Any]) -> Bool {
    // Untrusted extensions only reach "set"; only the host-only "set-clamped" operation
    // may opt into best-effort app-clamping acceptance.
    guard operation == "set-clamped" else { return false }
    return (request["allowAppClamping"] as? Bool) == true
}

func setBounds(_ request: [String: Any], allowHostClamping: Bool = false) throws -> Any {
    let (pid, number, _, window) = try targetWindow(request)
    let process = configureAXTimeout(AXUIElementCreateApplication(pid))
    // AX omits inactive-Space windows; retain a handle when available, or resolve after moving.
    let originalElement = matchingElement(window, targetWindowID: number, in: process)
    var expectedDisplayUUID: String?
    var expectedScreenNumber: String?
    if let desktopID = request["desktopId"] as? String {
        if desktopID.hasPrefix("space:") {
            guard let id = UInt64(desktopID.dropFirst("space:".count)),
                  let api = spacesAPI(), api.spacesForWindow != nil,
                  let targetSpace = api.spaces.first(where: { ($0["id"] as? UInt64) == id }) else {
                throw NSError(domain: "XCast", code: 12, userInfo: [NSLocalizedDescriptionKey: "desktop is unavailable"])
            }
            if let display = targetSpace["display"] as? String, !display.isEmpty {
                expectedDisplayUUID = display
            }
            let currentSpaces = spaceIDs(for: number, api: api)
            if !currentSpaces.contains(id) {
                guard (targetSpace["type"] as? Int) == 0 else {
                    throw NSError(domain: "XCast", code: 12, userInfo: [NSLocalizedDescriptionKey: "target desktop is not a user Space"])
                }
                let fallbackCurrentDisplay: String? = (window[kCGWindowBounds as String] as? NSDictionary)
                    .flatMap { CGRect(dictionaryRepresentation: $0) }
                    .flatMap { screen(for: $0) }
                    .flatMap { displayIdentifier(for: $0) }
                let skipSpaceMove = shouldSkipSpaceMoveForActiveCrossDisplay(
                    targetSpaceID: id,
                    currentSpaceIDs: currentSpaces,
                    fallbackCurrentDisplay: fallbackCurrentDisplay,
                    spaces: api.spaces,
                    bounds: request["bounds"]
                )
                if !skipSpaceMove {
                    guard moveWindowToSpace(number, id) != 0 else {
                        throw NSError(domain: "XCast", code: 13, userInfo: [NSLocalizedDescriptionKey: "cross-Space window movement is not supported"])
                    }
                    let deadline = Date().addingTimeInterval(3)
                    while !spaceIDs(for: number, api: api).contains(id) && Date() < deadline {
                        RunLoop.current.run(until: Date().addingTimeInterval(0.05))
                    }
                    guard spaceIDs(for: number, api: api).contains(id) else {
                        throw NSError(domain: "XCast", code: 19, userInfo: [NSLocalizedDescriptionKey: "window did not move to the target Space in time"])
                    }
                }
            }
        } else if desktopID.hasPrefix("screen:") {
            expectedScreenNumber = String(desktopID.dropFirst("screen:".count))
        } else {
            throw NSError(domain: "XCast", code: 12, userInfo: [NSLocalizedDescriptionKey: "desktop is unavailable"])
        }
    }
    if !hasBoundsChanges(request["bounds"]) {
        return NSNull()
    }
    guard let element = originalElement ?? matchingElement(window, targetWindowID: number, in: process) else {
        throw NSError(domain: "XCast", code: 2, userInfo: [NSLocalizedDescriptionKey: "window is unavailable to Accessibility"])
    }
    configureAXTimeout(element)
    // Chromium/Electron apps enable AXEnhancedUserInterface which introduces laggy AX
    // animation and incomplete shrinks; temporarily disable it during move/resize and restore.
    let enhancedUIKey = "AXEnhancedUserInterface" as CFString
    let hadEnhancedUI = (attribute(process, "AXEnhancedUserInterface") as? Bool) == true
    if hadEnhancedUI {
        _ = AXUIElementSetAttributeValue(process, enhancedUIKey, kCFBooleanFalse)
    }
    defer {
        if hadEnhancedUI {
            _ = AXUIElementSetAttributeValue(process, enhancedUIKey, kCFBooleanTrue)
        }
    }
    if request["bounds"] is [String: Any], attribute(element, "AXFullScreen") as? Bool == true {
        guard settable(element, "AXFullScreen"),
              AXUIElementSetAttributeValue(element, "AXFullScreen" as CFString, kCFBooleanFalse) == .success else {
            throw NSError(domain: "XCast", code: 17, userInfo: [NSLocalizedDescriptionKey: "window cannot exit fullscreen"])
        }
        // The AX flag changes before the fullscreen animation finishes; wait for stable geometry.
        let start = Date()
        var previous: CGRect?
        var stable = 0
        var completed = false
        while Date().timeIntervalSince(start) < 10 {
            Thread.sleep(forTimeInterval: 0.1)
            guard attribute(element, "AXFullScreen") as? Bool == false,
                  let origin = point(element), let dimensions = size(element) else { stable = 0; continue }
            let frame = CGRect(origin: origin, size: dimensions)
            if let last = previous, abs(frame.minX - last.minX) < 1, abs(frame.minY - last.minY) < 1,
               abs(frame.width - last.width) < 1, abs(frame.height - last.height) < 1 {
                stable += 1
            } else { stable = 0 }
            previous = frame
            if Date().timeIntervalSince(start) >= 1 && stable >= 3 { completed = true; break }
        }
        guard completed else {
            throw NSError(domain: "XCast", code: 18, userInfo: [NSLocalizedDescriptionKey: "window did not exit fullscreen in time"])
        }
    }
    if request["bounds"] as? String == "fullscreen" {
        guard settable(element, "AXFullScreen"),
              AXUIElementSetAttributeValue(element, "AXFullScreen" as CFString, kCFBooleanTrue) == .success else {
            throw NSError(domain: "XCast", code: 3, userInfo: [NSLocalizedDescriptionKey: "window cannot enter fullscreen"])
        }
        return ["bounds": "fullscreen"]
    }
    guard let bounds = request["bounds"] as? [String: Any] else {
        throw NSError(domain: "XCast", code: 3, userInfo: [NSLocalizedDescriptionKey: "invalid window bounds"])
    }
    guard let originalPosition = point(element), let originalSize = size(element) else {
        throw NSError(domain: "XCast", code: 4, userInfo: [NSLocalizedDescriptionKey: "window geometry is unavailable"])
    }
    var targetPosition = originalPosition
    var targetSize = originalSize
    let position = bounds["position"] as? [String: Double] ?? [:]
    let sizeFields = bounds["size"] as? [String: Double] ?? [:]
    if let x = position["x"] { targetPosition.x = x }
    if let y = position["y"] { targetPosition.y = y }
    if let width = sizeFields["width"] { targetSize.width = width }
    if let height = sizeFields["height"] { targetSize.height = height }
    let requestedFields = Set(position.keys).union(sizeFields.keys)
    let allowAppClamping = allowHostClamping && (request["allowAppClamping"] as? Bool) == true
    let targetFrame = CGRect(origin: targetPosition, size: targetSize)
    let targetScreenUUID: String? = {
        if let expected = expectedDisplayUUID,
           NSScreen.screens.contains(where: { displayIdentifier(for: $0) == expected }) {
            return expected
        }
        return screen(for: targetFrame).flatMap { displayIdentifier(for: $0) }
    }()

    func matchesTargetDisplay(_ actual: CGRect) -> Bool {
        if let expectedUUID = targetScreenUUID, !expectedUUID.isEmpty {
            return screen(for: actual).flatMap { displayIdentifier(for: $0) } == expectedUUID
        }
        if let expectedNum = expectedScreenNumber, !expectedNum.isEmpty {
            let actualNum = (screen(for: actual)?.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.stringValue
            return actualNum == expectedNum
        }
        return true
    }

    func setAXPosition(_ origin: CGPoint, restoring: Bool) throws {
        var origin = origin
        if let value = AXValueCreate(.cgPoint, &origin),
           AXUIElementSetAttributeValue(element, kAXPositionAttribute as CFString, value) == .success {
            return
        }
        if !restoring {
            throw NSError(domain: "XCast", code: 5, userInfo: [NSLocalizedDescriptionKey: "window position change failed"])
        }
    }

    func setAXSize(_ dimensions: CGSize, restoring: Bool) throws {
        var dimensions = dimensions
        if let value = AXValueCreate(.cgSize, &dimensions),
           AXUIElementSetAttributeValue(element, kAXSizeAttribute as CFString, value) == .success {
            return
        }
        if !restoring {
            throw NSError(domain: "XCast", code: 7, userInfo: [NSLocalizedDescriptionKey: "window size change failed"])
        }
    }

    func apply(_ origin: CGPoint, _ dimensions: CGSize, restoring: Bool = false) throws {
        let wantPosition = restoring || !position.isEmpty
        let wantSize = restoring || !sizeFields.isEmpty
        if wantPosition && wantSize {
            // Multi-pass size/position avoids macOS clamping an oversized window when moving
            // across displays or to a right/bottom tile: shrink only axes exceeding target,
            // move to target display/position, apply final size, then re-apply position/size
            // and re-anchor position if resizing drifted origin.
            if let shrink = preMoveShrinkSize(current: size(element) ?? originalSize, target: dimensions) {
                try setAXSize(shrink, restoring: restoring)
            }
            try setAXPosition(origin, restoring: restoring)
            try setAXSize(dimensions, restoring: restoring)
            if let actualOrigin = point(element),
               abs(actualOrigin.x - origin.x) > 1 || abs(actualOrigin.y - origin.y) > 1 {
                try setAXPosition(origin, restoring: restoring)
            }
            if let actualSize = size(element),
               abs(actualSize.width - dimensions.width) > 1 || abs(actualSize.height - dimensions.height) > 1 {
                try setAXSize(dimensions, restoring: restoring)
            }
            if let actualOrigin = point(element),
               abs(actualOrigin.x - origin.x) > 1 || abs(actualOrigin.y - origin.y) > 1 {
                try setAXPosition(origin, restoring: restoring)
            }
        } else if wantPosition {
            try setAXPosition(origin, restoring: restoring)
        } else if wantSize {
            try setAXSize(dimensions, restoring: restoring)
        }
    }

    func settled(at frame: CGRect, fields: Set<String>, allowClamping: Bool, restoring: Bool = false) -> CGRect? {
        let start = Date()
        let deadline = start.addingTimeInterval(1.2)
        var matching = 0
        var previousFrame: CGRect?
        var stableCount = 0
        var retryCount = 0
        var firstCheck = true
        let positionFields = Set(position.keys)
        let sizeFieldKeys = Set(sizeFields.keys)
        while Date() < deadline {
            if firstCheck {
                firstCheck = false
            } else {
                Thread.sleep(forTimeInterval: 0.02)
            }
            guard let origin = point(element), let dimensions = size(element) else {
                matching = 0
                previousFrame = nil
                stableCount = 0
                continue
            }
            let actual = CGRect(origin: origin, size: dimensions)
            if geometryMatches(actual, frame, fields: fields) {
                matching += 1
                if matching >= 2 { return actual }
            } else {
                matching = 0
                let elapsed = Date().timeIntervalSince(start)
                let nextRetryAt = retryCount == 0 ? 0.10 : 0.24
                if !restoring && retryCount < 2 && elapsed >= nextRetryAt {
                    var retried = false
                    let needPosition = !position.isEmpty && !geometryMatches(actual, frame, fields: positionFields)
                    let needSize = !sizeFields.isEmpty && !geometryMatches(actual, frame, fields: sizeFieldKeys)
                    if needPosition && needSize {
                        if var shrink = preMoveShrinkSize(current: actual.size, target: frame.size),
                           let shrinkValue = AXValueCreate(.cgSize, &shrink) {
                            _ = AXUIElementSetAttributeValue(element, kAXSizeAttribute as CFString, shrinkValue)
                            retried = true
                        }
                        var p = frame.origin
                        if let value = AXValueCreate(.cgPoint, &p) {
                            _ = AXUIElementSetAttributeValue(element, kAXPositionAttribute as CFString, value)
                            retried = true
                        }
                        var s = frame.size
                        if let value = AXValueCreate(.cgSize, &s) {
                            _ = AXUIElementSetAttributeValue(element, kAXSizeAttribute as CFString, value)
                            retried = true
                        }
                        if let postOrigin = point(element),
                           abs(postOrigin.x - frame.minX) > 1 || abs(postOrigin.y - frame.minY) > 1 {
                            var rp = frame.origin
                            if let value = AXValueCreate(.cgPoint, &rp) {
                                _ = AXUIElementSetAttributeValue(element, kAXPositionAttribute as CFString, value)
                                retried = true
                            }
                        }
                    } else {
                        if needPosition {
                            var p = frame.origin
                            if let value = AXValueCreate(.cgPoint, &p) {
                                _ = AXUIElementSetAttributeValue(element, kAXPositionAttribute as CFString, value)
                                retried = true
                            }
                        }
                        if needSize {
                            var s = frame.size
                            if let value = AXValueCreate(.cgSize, &s) {
                                _ = AXUIElementSetAttributeValue(element, kAXSizeAttribute as CFString, value)
                                retried = true
                            }
                        }
                    }
                    retryCount += 1
                    if retried {
                        previousFrame = nil
                        stableCount = 0
                        continue
                    }
                }
            }
            if allowClamping {
                if let prev = previousFrame, frameMatchesWithinTolerance(actual, prev, tolerance: 1) {
                    stableCount += 1
                } else {
                    stableCount = 0
                }
                previousFrame = actual
                if shouldAcceptClampedSettled(
                    retryCount: retryCount,
                    elapsed: Date().timeIntervalSince(start),
                    stableCount: stableCount,
                    onTargetDisplay: matchesTargetDisplay(actual)
                ) {
                    return actual
                }
            }
        }
        return nil
    }
    do {
        try apply(targetPosition, targetSize)
        // AX can return success before AppKit clamps or ignores a cross-display rectangle.
        guard let settledFrame = settled(at: targetFrame, fields: requestedFields, allowClamping: allowAppClamping) else {
            throw NSError(domain: "XCast", code: 21, userInfo: [NSLocalizedDescriptionKey: "window manager did not apply requested bounds"])
        }
        return [
            "bounds": [
                "position": ["x": settledFrame.minX, "y": settledFrame.minY],
                "size": ["width": settledFrame.width, "height": settledFrame.height],
            ],
        ]
    } catch {
        try? apply(originalPosition, originalSize, restoring: true)
        let restored = settled(at: CGRect(origin: originalPosition, size: originalSize), fields: ["x", "y", "width", "height"], allowClamping: false, restoring: true) != nil
        throw NSError(domain: "XCast", code: 21, userInfo: [NSLocalizedDescriptionKey:
            "\(error.localizedDescription); original geometry \(restored ? "restored" : "restoration not confirmed")"])
    }
}

func raiseWindow(_ request: [String: Any]) throws {
    let (pid, number, app, window) = try targetWindow(request)
    let process = configureAXTimeout(AXUIElementCreateApplication(pid))
    guard let element = matchingElement(window, targetWindowID: number, in: process) else {
        throw NSError(domain: "XCast", code: 2, userInfo: [NSLocalizedDescriptionKey: "window is not accessible"])
    }
    configureAXTimeout(element)
    if (attribute(element, kAXMinimizedAttribute as String) as? Bool) == true {
        return
    }
    AXUIElementPerformAction(element, kAXRaiseAction as CFString)
    if (request["activateApp"] as? Bool) == true {
        app.activate(options: [.activateIgnoringOtherApps])
    }
}

func focusWindow(_ request: [String: Any]) throws {
    let (pid, number, app, window) = try targetWindow(request)
    let process = configureAXTimeout(AXUIElementCreateApplication(pid))
    guard let element = matchingElement(window, targetWindowID: number, in: process) else {
        throw NSError(domain: "XCast", code: 2, userInfo: [NSLocalizedDescriptionKey: "window is not accessible"])
    }
    configureAXTimeout(element)
    if (attribute(element, kAXMinimizedAttribute as String) as? Bool) == true {
        AXUIElementSetAttributeValue(element, kAXMinimizedAttribute as CFString, kCFBooleanFalse)
    }
    AXUIElementPerformAction(element, kAXRaiseAction as CFString)
    app.activate(options: [.activateIgnoringOtherApps])
}

// Acceptance-only inspection for a known window ID. The public SDK intentionally
// exposes active-Space windows only, so the acceptance harness needs this bounded
// native readback to prove a cross-Space move before restoring the fixture.
func spaceMembership(_ request: [String: Any]) throws -> [String: Any] {
    guard let id = request["id"] as? String,
          let parts = id.split(separator: ":").map(String.init) as [String]?,
          parts.count == 2, let pid = Int32(parts[0]), let number = UInt32(parts[1]),
          pid != ProcessInfo.processInfo.processIdentifier,
          pid != Int32(CommandLine.arguments[2]) else {
        throw NSError(domain: "XCast", code: 14, userInfo: [NSLocalizedDescriptionKey: "invalid window id"])
    }
    guard let api = spacesAPI(), api.spacesForWindow != nil else {
        throw NSError(domain: "XCast", code: 15, userInfo: [NSLocalizedDescriptionKey: "space membership unavailable"])
    }
    let ids = spaceIDs(for: number, api: api)
    guard !ids.isEmpty else {
        throw NSError(domain: "XCast", code: 16, userInfo: [NSLocalizedDescriptionKey: "window space membership unavailable"])
    }
    return ["id": id, "desktopIds": ids.map { "space:\($0)" }]
}

do {
    guard CommandLine.arguments.count >= 2 else { throw NSError(domain: "XCast", code: 8, userInfo: [NSLocalizedDescriptionKey: "operation required"]) }
    let operation = CommandLine.arguments[1]
    var result: Any = NSNull()
    switch operation {
    case "geometry-check":
        let screens = [CGRect(x: 0, y: 0, width: 1800, height: 1169),
                       CGRect(x: -2560, y: 0, width: 2560, height: 1440),
                       CGRect(x: 0, y: -900, width: 1600, height: 900)]
        precondition(screenIndex(for: CGRect(x: -2000, y: 1200, width: 500, height: 200), in: screens) == 1)
        precondition(screenIndex(for: CGRect(x: 100, y: -800, width: 500, height: 200), in: screens) == 2)
        precondition(screenIndex(for: CGRect(x: -400, y: 100, width: 500, height: 200), in: screens) == 1)
        precondition(screenIndex(for: CGRect(x: 5000, y: 100, width: 500, height: 200), in: screens) == nil)
        let mainVisible = visibleDisplayFrame(
            displayBounds: CGRect(x: 0, y: 0, width: 1800, height: 1169),
            screenFrame: CGRect(x: 0, y: 0, width: 1800, height: 1169),
            visibleFrame: CGRect(x: 70, y: 40, width: 1730, height: 1091)
        )
        precondition(mainVisible == CGRect(x: 70, y: 38, width: 1730, height: 1091))
        let leftVisible = visibleDisplayFrame(
            displayBounds: CGRect(x: -2560, y: 0, width: 2560, height: 1440),
            screenFrame: CGRect(x: -2560, y: -271, width: 2560, height: 1440),
            visibleFrame: CGRect(x: -2560, y: -231, width: 2560, height: 1375)
        )
        precondition(leftVisible == CGRect(x: -2560, y: 25, width: 2560, height: 1375))
        let secondaryWithMenubar = visibleDisplayFrame(
            displayBounds: CGRect(x: -2560, y: 0, width: 2560, height: 1440),
            screenFrame: CGRect(x: -2560, y: -271, width: 2560, height: 1440),
            visibleFrame: CGRect(x: -2560, y: -271, width: 2560, height: 1440),
            menuBarFrames: [
                CGRect(x: 0, y: 0, width: 1800, height: 39),
                CGRect(x: -2560, y: 0, width: 2560, height: 30)
            ]
        )
        precondition(secondaryWithMenubar == CGRect(x: -2560, y: 30, width: 2560, height: 1410))
        let secondaryAutoHiddenMenubar = visibleDisplayFrame(
            displayBounds: CGRect(x: -2560, y: 0, width: 2560, height: 1440),
            screenFrame: CGRect(x: -2560, y: -271, width: 2560, height: 1440),
            visibleFrame: CGRect(x: -2560, y: -271, width: 2560, height: 1440),
            menuBarFrames: [
                CGRect(x: -2560, y: -30, width: 2560, height: 30)
            ]
        )
        precondition(secondaryAutoHiddenMenubar == CGRect(x: -2560, y: 0, width: 2560, height: 1440))
        result = ["passed": 8]
    case "bounds-check":
        precondition(!hasBoundsChanges(nil))
        precondition(!hasBoundsChanges([String: Any]()))
        precondition(!hasBoundsChanges(["position": [:], "size": [:]]))
        precondition(hasBoundsChanges(["position": ["x": 0]]))
        precondition(hasBoundsChanges(["size": ["width": 600]]))
        precondition(hasBoundsChanges("fullscreen"))
        let target = CGRect(x: -400, y: 100, width: 600, height: 300)
        precondition(geometryMatches(target, target))
        precondition(geometryMatches(target.offsetBy(dx: 2, dy: -2), target))
        precondition(!geometryMatches(target.offsetBy(dx: -2560, dy: 12), target))
        precondition(!geometryMatches(CGRect(x: -400, y: 100, width: 500, height: 300), target))
        precondition(geometryMatches(target.offsetBy(dx: 100, dy: 100), target, fields: ["width"]))
        precondition(!geometryMatches(CGRect(x: -400, y: 100, width: 500, height: 300), target, fields: ["width"]))
        result = ["passed": 12]
    case "matching-check":
        let overlap = CGRect(x: 0, y: 39, width: 900, height: 1083)
        // Exact CGWindowID disambiguates overlapping same-app windows regardless of order or title.
        let idCandidates = [
            AXWindowCandidate(index: 0, windowID: 101, bounds: overlap, title: "W1"),
            AXWindowCandidate(index: 1, windowID: 102, bounds: overlap, title: "W2"),
            AXWindowCandidate(index: 2, windowID: 103, bounds: overlap, title: "W3"),
        ]
        var claimed: Set<Int> = []
        precondition(matchWindowCandidate(targetWindowID: 103, targetBounds: overlap, targetTitle: "W1", candidates: idCandidates, claimedIndices: &claimed) == 2)
        precondition(matchWindowCandidate(targetWindowID: 101, targetBounds: overlap, targetTitle: nil, candidates: idCandidates, claimedIndices: &claimed) == 0)
        // Never alias a missing/inactive-Space CGWindowID onto another element with a different known CGWindowID.
        precondition(matchWindowCandidate(targetWindowID: 999, targetBounds: overlap, targetTitle: "W2", candidates: idCandidates, claimedIndices: &claimed) == nil)
        precondition(matchWindowCandidate(targetWindowID: 102, targetBounds: overlap, targetTitle: nil, candidates: idCandidates, claimedIndices: &claimed) == 1)

        // Fallback when _AXUIElementGetWindow is unavailable (nil windowID): match by bounds + title and never double-claim.
        let fallbackCandidates = [
            AXWindowCandidate(index: 0, windowID: nil, bounds: overlap, title: "Alpha"),
            AXWindowCandidate(index: 1, windowID: nil, bounds: overlap, title: "Beta"),
            AXWindowCandidate(index: 2, windowID: nil, bounds: overlap, title: "Beta"),
        ]
        var fallbackClaimed: Set<Int> = []
        precondition(matchWindowCandidate(targetWindowID: 201, targetBounds: overlap, targetTitle: "Beta", candidates: fallbackCandidates, claimedIndices: &fallbackClaimed) == 1)
        precondition(matchWindowCandidate(targetWindowID: 202, targetBounds: overlap, targetTitle: "Beta", candidates: fallbackCandidates, claimedIndices: &fallbackClaimed) == 2)
        precondition(matchWindowCandidate(targetWindowID: 203, targetBounds: overlap, targetTitle: nil, candidates: fallbackCandidates, claimedIndices: &fallbackClaimed) == 0)
        precondition(matchWindowCandidate(targetWindowID: 204, targetBounds: overlap, targetTitle: nil, candidates: fallbackCandidates, claimedIndices: &fallbackClaimed) == nil)

        // Cross-display active space bypass rules.
        let mockSpaces: [[String: Any]] = [
            ["id": UInt64(5), "display": "DISP-1", "active": true, "type": 0],
            ["id": UInt64(6), "display": "DISP-1", "active": false, "type": 0],
            ["id": UInt64(3930), "display": "DISP-2", "active": true, "type": 0],
            ["id": UInt64(3931), "display": "DISP-2", "active": true, "type": 4],
            ["id": UInt64(3932), "display": "DISP-2", "active": false, "type": 0],
        ]
        let rectBounds: [String: Any] = ["position": ["x": 0.0, "y": 39.0], "size": ["width": 900.0, "height": 542.0]]
        // Active user space on another display + bounds -> skip stubbed moveWindowToSpace.
        precondition(shouldSkipSpaceMoveForActiveCrossDisplay(targetSpaceID: 5, currentSpaceIDs: [3930], fallbackCurrentDisplay: nil, spaces: mockSpaces, bounds: rectBounds))
        // Inactive source space on Display 2 -> active target space on Display 1 must NOT skip.
        precondition(!shouldSkipSpaceMoveForActiveCrossDisplay(targetSpaceID: 5, currentSpaceIDs: [3932], fallbackCurrentDisplay: nil, spaces: mockSpaces, bounds: rectBounds))
        // Desktop-only (no bounds) -> must NOT skip.
        precondition(!shouldSkipSpaceMoveForActiveCrossDisplay(targetSpaceID: 5, currentSpaceIDs: [3930], fallbackCurrentDisplay: nil, spaces: mockSpaces, bounds: nil))
        // Inactive space -> must NOT skip.
        precondition(!shouldSkipSpaceMoveForActiveCrossDisplay(targetSpaceID: 6, currentSpaceIDs: [3930], fallbackCurrentDisplay: nil, spaces: mockSpaces, bounds: rectBounds))
        // Fullscreen space (type 4) -> must NOT skip.
        precondition(!shouldSkipSpaceMoveForActiveCrossDisplay(targetSpaceID: 3931, currentSpaceIDs: [5], fallbackCurrentDisplay: nil, spaces: mockSpaces, bounds: rectBounds))
        // Same display -> must NOT skip.
        precondition(!shouldSkipSpaceMoveForActiveCrossDisplay(targetSpaceID: 5, currentSpaceIDs: [5], fallbackCurrentDisplay: nil, spaces: mockSpaces, bounds: rectBounds))
        precondition(!shouldSkipSpaceMoveForActiveCrossDisplay(targetSpaceID: 6, currentSpaceIDs: [5], fallbackCurrentDisplay: nil, spaces: mockSpaces, bounds: rectBounds))
        // Untrusted "set" must NEVER honor allowAppClamping; only host-only "set-clamped" may.
        precondition(!resolveAllowAppClamping(operation: "set", request: ["allowAppClamping": true]))
        precondition(resolveAllowAppClamping(operation: "set-clamped", request: ["allowAppClamping": true]))
        precondition(!resolveAllowAppClamping(operation: "set-clamped", request: [:]))
        // Manageable window element filtering rejects tooltips/overlays/minimized/desktop.
        precondition(isManageableWindowElement(role: "AXWindow", subrole: "AXStandardWindow", minimized: false))
        precondition(isManageableWindowElement(role: "AXWindow", subrole: "AXDialog", minimized: false))
        precondition(isManageableWindowElement(role: "AXWindow", subrole: nil, minimized: false))
        precondition(!isManageableWindowElement(role: "AXHelpTag", subrole: "AXUnknown", minimized: false))
        precondition(!isManageableWindowElement(role: "AXWindow", subrole: "AXUnknown", minimized: false))
        precondition(!isManageableWindowElement(role: "AXWindow", subrole: "AXSystemFloatingWindow", minimized: false))
        precondition(!isManageableWindowElement(role: "AXScrollArea", subrole: "AXDesktop", minimized: false))
        precondition(!isManageableWindowElement(role: "AXWindow", subrole: "AXStandardWindow", minimized: true))
        // Multi-Space desktop resolution matches any active Space ID on the window's screen.
        precondition(resolveWindowDesktopID(windowSpaceIDs: [9, 257], activeSpacesForScreen: [257], fallbackScreenID: "3", hasSpaceAPI: true) == "space:257")
        precondition(resolveWindowDesktopID(windowSpaceIDs: [9], activeSpacesForScreen: [257], fallbackScreenID: "3", hasSpaceAPI: true) == nil)
        precondition(resolveWindowDesktopID(windowSpaceIDs: [], activeSpacesForScreen: [257], fallbackScreenID: "3", hasSpaceAPI: true) == "screen:3")
        precondition(resolveWindowDesktopID(windowSpaceIDs: [5], activeSpacesForScreen: [], fallbackScreenID: "1", hasSpaceAPI: true) == "space:5")
        precondition(resolveWindowDesktopID(windowSpaceIDs: [5], activeSpacesForScreen: [5], fallbackScreenID: "1", hasSpaceAPI: false) == "screen:1")
        // Pre-move shrink clamps only axes larger than target without expanding smaller axes.
        precondition(preMoveShrinkSize(current: CGSize(width: 2560, height: 1000), target: CGSize(width: 1800, height: 1084)) == CGSize(width: 1800, height: 1000))
        precondition(preMoveShrinkSize(current: CGSize(width: 1000, height: 1410), target: CGSize(width: 1800, height: 1084)) == CGSize(width: 1000, height: 1084))
        precondition(preMoveShrinkSize(current: CGSize(width: 900, height: 700), target: CGSize(width: 1800, height: 1084)) == nil)
        // Clamped settlement waits until both retries have executed and geometry is stable on target display.
        precondition(!shouldAcceptClampedSettled(retryCount: 1, elapsed: 0.30, stableCount: 5, onTargetDisplay: true))
        precondition(!shouldAcceptClampedSettled(retryCount: 2, elapsed: 0.30, stableCount: 5, onTargetDisplay: true))
        precondition(!shouldAcceptClampedSettled(retryCount: 2, elapsed: 0.35, stableCount: 3, onTargetDisplay: true))
        precondition(!shouldAcceptClampedSettled(retryCount: 2, elapsed: 0.35, stableCount: 4, onTargetDisplay: false))
        precondition(shouldAcceptClampedSettled(retryCount: 2, elapsed: 0.35, stableCount: 4, onTargetDisplay: true))
        // Preferred active PID selects focused window, then main window, then first window of PID.
        let mockWins: [[String: Any]] = [["id": "100:11"], ["id": "200:21"], ["id": "200:22"]]
        precondition(preferredActiveIndex(windows: mockWins, preferredPID: 200, focusedWindowID: 22, mainWindowID: 21) == 2)
        precondition(preferredActiveIndex(windows: mockWins, preferredPID: 200, focusedWindowID: 999, mainWindowID: 21) == 1)
        precondition(preferredActiveIndex(windows: mockWins, preferredPID: 200, focusedWindowID: nil, mainWindowID: nil) == 1)
        precondition(preferredActiveIndex(windows: mockWins, preferredPID: 300, focusedWindowID: nil, mainWindowID: nil) == nil)
        result = ["passed": 43, "hasAXWindowIDSymbol": axUIElementGetWindow != nil]
    case "windows":
        try requireAccessibilityPermission()
        result = windows()
    case "active":
        try requireAccessibilityPermission()
        guard let active = windows(limit: 1).first else {
            throw NSError(domain: "XCast", code: 9, userInfo: [NSLocalizedDescriptionKey: "no active window"])
        }
        result = active
    case "desktops":
        result = desktops()
    case "windows-and-desktops":
        try requireAccessibilityPermission()
        let preferredPID: Int32? = {
            guard CommandLine.arguments.count >= 4,
                  let data = CommandLine.arguments[3].data(using: .utf8),
                  let req = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  let num = req["preferredActivePid"] as? NSNumber else { return nil }
            return num.int32Value
        }()
        let sharedSpaceAPI = spacesAPI()
        let wins = windows(spaceAPI: sharedSpaceAPI, preferredActivePID: preferredPID)
        let desks = desktops(precomputedWindows: wins, spaceAPI: sharedSpaceAPI)
        result = ["windows": wins, "desktops": desks]
    case "active-and-desktops":
        try requireAccessibilityPermission()
        let preferredPID: Int32? = {
            guard CommandLine.arguments.count >= 4,
                  let data = CommandLine.arguments[3].data(using: .utf8),
                  let req = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  let num = req["preferredActivePid"] as? NSNumber else { return nil }
            return num.int32Value
        }()
        let sharedSpaceAPI = spacesAPI()
        guard let active = windows(limit: 1, spaceAPI: sharedSpaceAPI, preferredActivePID: preferredPID).first else {
            throw NSError(domain: "XCast", code: 9, userInfo: [NSLocalizedDescriptionKey: "no active window"])
        }
        let desks = desktops(precomputedWindows: nil, spaceAPI: sharedSpaceAPI)
        result = ["active": active, "desktops": desks]
    case "set":
        guard CommandLine.arguments.count == 4,
              let data = CommandLine.arguments[3].data(using: .utf8),
              let request = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw NSError(domain: "XCast", code: 10, userInfo: [NSLocalizedDescriptionKey: "invalid request"])
        }
        result = try setBounds(request, allowHostClamping: false)
    case "set-clamped":
        guard CommandLine.arguments.count == 4,
              let data = CommandLine.arguments[3].data(using: .utf8),
              let request = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw NSError(domain: "XCast", code: 10, userInfo: [NSLocalizedDescriptionKey: "invalid request"])
        }
        result = try setBounds(request, allowHostClamping: resolveAllowAppClamping(operation: operation, request: request))
    case "focus":
        guard CommandLine.arguments.count == 4,
              let data = CommandLine.arguments[3].data(using: .utf8),
              let request = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw NSError(domain: "XCast", code: 10, userInfo: [NSLocalizedDescriptionKey: "invalid request"])
        }
        try focusWindow(request)
    case "raise":
        guard CommandLine.arguments.count == 4,
              let data = CommandLine.arguments[3].data(using: .utf8),
              let request = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw NSError(domain: "XCast", code: 10, userInfo: [NSLocalizedDescriptionKey: "invalid request"])
        }
        try raiseWindow(request)
    case "membership":
        guard CommandLine.arguments.count == 4,
              let data = CommandLine.arguments[3].data(using: .utf8),
              let request = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw NSError(domain: "XCast", code: 10, userInfo: [NSLocalizedDescriptionKey: "invalid request"])
        }
        result = try spaceMembership(request)
    default: throw NSError(domain: "XCast", code: 11, userInfo: [NSLocalizedDescriptionKey: "unknown operation"])
    }
    let data = try JSONSerialization.data(withJSONObject: result, options: [.fragmentsAllowed])
    FileHandle.standardOutput.write(data)
} catch {
    FileHandle.standardError.write(Data(error.localizedDescription.utf8))
    exit(1)
}
