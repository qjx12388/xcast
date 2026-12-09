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

private func visibleDisplayFrame(displayBounds: CGRect, screenFrame: CGRect, visibleFrame: CGRect) -> CGRect {
    let leftInset = visibleFrame.minX - screenFrame.minX
    let topInset = screenFrame.maxY - visibleFrame.maxY
    return CGRect(
        x: displayBounds.minX + leftInset,
        y: displayBounds.minY + topInset,
        width: visibleFrame.width,
        height: visibleFrame.height
    )
}

private func visibleDisplayFrame(for screen: NSScreen) -> CGRect {
    guard let id = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber else {
        return screen.visibleFrame
    }
    return visibleDisplayFrame(
        displayBounds: CGDisplayBounds(id.uint32Value),
        screenFrame: screen.frame,
        visibleFrame: screen.visibleFrame
    )
}

private func spaceID(for window: UInt32) -> String? {
    guard let api = spacesAPI(), let id = spaceIDs(for: window, api: api).first, id != 0 else { return nil }
    return "space:\(id)"
}

private let axMessagingTimeoutSeconds: Float = 1.5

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

func matchingElement(_ window: [String: Any], in process: AXUIElement) -> AXUIElement? {
    configureAXTimeout(process)
    guard let dictionary = window[kCGWindowBounds as String] as? NSDictionary,
          let bounds = CGRect(dictionaryRepresentation: dictionary),
          let elements = attribute(process, kAXWindowsAttribute as String) as? [AXUIElement] else { return nil }
    return elements.first { element in
        configureAXTimeout(element)
        guard let origin = point(element), let dimensions = size(element) else { return false }
        return abs(origin.x - bounds.minX) < 16 && abs(origin.y - bounds.minY) < 16 &&
            abs(dimensions.width - bounds.width) < 16 && abs(dimensions.height - bounds.height) < 16
    }
}

func settable(_ element: AXUIElement, _ name: String) -> Bool {
    var allowed = DarwinBoolean(false)
    return AXUIElementIsAttributeSettable(element, name as CFString, &allowed) == .success && allowed.boolValue
}

func windows() -> [[String: Any]] {
    var result: [[String: Any]] = []
    let hostPID = Int32(CommandLine.arguments.count > 2 ? CommandLine.arguments[2] : "") ?? 0
    let visible = visibleWindows()
    let spaceAPI = spacesAPI()
    let activeSpacesByDisplay = Dictionary(grouping: spaceAPI?.spaces ?? [], by: { $0["display"] as? String ?? "" })
        .mapValues { $0.compactMap { ($0["active"] as? Bool) == true ? $0["id"] as? UInt64 : nil } }
    let applications = Dictionary(uniqueKeysWithValues: NSWorkspace.shared.runningApplications.map { ($0.processIdentifier, $0) })
    for window in visible {
        guard let pid = (window[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value,
              pid != hostPID, pid != ProcessInfo.processInfo.processIdentifier,
              let number = window[kCGWindowNumber as String] as? NSNumber,
              let app = applications[pid], app.activationPolicy == .regular else { continue }
        let process = configureAXTimeout(AXUIElementCreateApplication(app.processIdentifier))
        guard let element = matchingElement(window, in: process),
              let origin = point(element), let dimensions = size(element), dimensions.width > 0, dimensions.height > 0 else { continue }
            let frame = CGRect(origin: origin, size: dimensions)
            guard let screen = screen(for: frame) else { continue }
            let title = attribute(element, kAXTitleAttribute as String) as? String ?? ""
            let path = app.bundleURL?.path ?? ""
            let fullScreen = attribute(element, "AXFullScreen") as? Bool == true
            let desktopID = {
                if let api = spaceAPI, let id = spaceIDs(for: number.uint32Value, api: api).first, id != 0 {
                    return "space:\(id)"
                }
                let screenID = (screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.stringValue ?? "0"
                return "screen:\(screenID)"
            }()
            if spaceAPI != nil,
               desktopID.hasPrefix("space:"),
               let current = activeSpacesByDisplay[displayIdentifier(for: screen) ?? ""],
               !current.isEmpty,
               !current.contains(where: { desktopID == "space:\($0)" }) { continue }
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
    }
    return result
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
    guard AXIsProcessTrusted() else {
        throw NSError(domain: "XCast", code: 20, userInfo: [NSLocalizedDescriptionKey: "Accessibility permission is required"])
    }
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

func setBounds(_ request: [String: Any]) throws {
    let (pid, number, _, window) = try targetWindow(request)
    let process = configureAXTimeout(AXUIElementCreateApplication(pid))
    // AX omits inactive-Space windows; retain a handle when available, or resolve after moving.
    let originalElement = matchingElement(window, in: process)
    if let desktopID = request["desktopId"] as? String {
        if desktopID.hasPrefix("space:") {
            guard let id = UInt64(desktopID.dropFirst("space:".count)),
                  let api = spacesAPI(), api.spacesForWindow != nil,
                  api.spaces.contains(where: { ($0["id"] as? UInt64) == id }) else {
                throw NSError(domain: "XCast", code: 12, userInfo: [NSLocalizedDescriptionKey: "desktop is unavailable"])
            }
            if !spaceIDs(for: number, api: api).contains(id) {
                guard api.spaces.contains(where: { ($0["id"] as? UInt64) == id && ($0["type"] as? Int) == 0 }) else {
                    throw NSError(domain: "XCast", code: 12, userInfo: [NSLocalizedDescriptionKey: "target desktop is not a user Space"])
                }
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
        } else if !desktopID.hasPrefix("screen:") {
            throw NSError(domain: "XCast", code: 12, userInfo: [NSLocalizedDescriptionKey: "desktop is unavailable"])
        }
    }
    if !hasBoundsChanges(request["bounds"]) {
        return
    }
    guard let element = originalElement ?? matchingElement(window, in: process) else {
        throw NSError(domain: "XCast", code: 2, userInfo: [NSLocalizedDescriptionKey: "window is unavailable to Accessibility"])
    }
    configureAXTimeout(element)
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
        return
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
    func apply(_ origin: CGPoint, _ dimensions: CGSize, restoring: Bool = false) throws {
        if restoring || !position.isEmpty {
            var origin = origin
            if let value = AXValueCreate(.cgPoint, &origin), AXUIElementSetAttributeValue(element, kAXPositionAttribute as CFString, value) == .success {
                // Continue to size restoration even if restoring position fails.
            } else if !restoring {
                throw NSError(domain: "XCast", code: 5, userInfo: [NSLocalizedDescriptionKey: "window position change failed"])
            }
        }
        if restoring || !sizeFields.isEmpty {
            var dimensions = dimensions
            if let value = AXValueCreate(.cgSize, &dimensions), AXUIElementSetAttributeValue(element, kAXSizeAttribute as CFString, value) == .success {
            } else if !restoring {
                throw NSError(domain: "XCast", code: 7, userInfo: [NSLocalizedDescriptionKey: "window size change failed"])
            }
        }
    }
    func settled(at frame: CGRect, fields: Set<String>) -> Bool {
        let deadline = Date().addingTimeInterval(1.2)
        var matching = 0
        while Date() < deadline {
            Thread.sleep(forTimeInterval: 0.05)
            if let origin = point(element), let dimensions = size(element),
               geometryMatches(CGRect(origin: origin, size: dimensions), frame, fields: fields) {
                matching += 1
                if matching >= 4 { return true }
            } else { matching = 0 }
        }
        return false
    }
    do {
        try apply(targetPosition, targetSize)
        // AX can return success before AppKit clamps or ignores a cross-display rectangle.
        guard settled(at: CGRect(origin: targetPosition, size: targetSize), fields: requestedFields) else {
            throw NSError(domain: "XCast", code: 21, userInfo: [NSLocalizedDescriptionKey: "window manager did not apply requested bounds"])
        }
    } catch {
        try? apply(originalPosition, originalSize, restoring: true)
        let restored = settled(at: CGRect(origin: originalPosition, size: originalSize), fields: ["x", "y", "width", "height"])
        throw NSError(domain: "XCast", code: 21, userInfo: [NSLocalizedDescriptionKey:
            "\(error.localizedDescription); original geometry \(restored ? "restored" : "restoration not confirmed")"])
    }
}

func focusWindow(_ request: [String: Any]) throws {
    let (pid, _, app, window) = try targetWindow(request)
    let process = configureAXTimeout(AXUIElementCreateApplication(pid))
    guard let element = matchingElement(window, in: process) else {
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
        result = ["passed": 6]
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
    case "windows": result = windows()
    case "active":
        guard let active = windows().first(where: { $0["active"] as? Bool == true }) else {
            throw NSError(domain: "XCast", code: 9, userInfo: [NSLocalizedDescriptionKey: "no active window"])
        }
        result = active
    case "desktops":
        if let api = spacesAPI(), !api.spaces.isEmpty {
            result = api.spaces.map { space -> [String: Any] in
                let id = (space["id"] as? UInt64) ?? 0
                let displayID = space["display"] as? String ?? ""
                let screen = NSScreen.screens.first(where: { displayIdentifier(for: $0) == displayID }) ?? NSScreen.screens.first
                let spaceType = (space["type"] as? Int) == 4 ? "fullscreen" : "user"
                let frame = screen.map { visibleDisplayFrame(for: $0) } ?? .zero
                return ["id": "space:\(id)", "screenId": space["display"] as? String ?? "",
                        "active": space["active"] as? Bool ?? false,
                        "size": ["width": screen?.frame.width ?? 0, "height": screen?.frame.height ?? 0],
                        "frame": ["x": frame.minX, "y": frame.minY, "width": frame.width, "height": frame.height],
                        "type": spaceType]
            }
            break
        }
        let fullscreenScreens = Set(windows().compactMap { window -> String? in
            window["bounds"] as? String == "fullscreen" ? window["desktopId"] as? String : nil
        })
        result = NSScreen.screens.map { screen -> [String: Any] in
            let screenID = (screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.stringValue ?? "0"
            let frame = visibleDisplayFrame(for: screen)
            return ["id": "screen:\(screenID)", "screenId": screenID, "active": true,
                    "size": ["width": screen.frame.width, "height": screen.frame.height],
                    "frame": ["x": frame.minX, "y": frame.minY, "width": frame.width, "height": frame.height],
                    "type": fullscreenScreens.contains("screen:\(screenID)") ? "fullscreen" : "user"]
        }
    case "set":
        guard CommandLine.arguments.count == 4,
              let data = CommandLine.arguments[3].data(using: .utf8),
              let request = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw NSError(domain: "XCast", code: 10, userInfo: [NSLocalizedDescriptionKey: "invalid request"])
        }
        try setBounds(request)
    case "focus":
        guard CommandLine.arguments.count == 4,
              let data = CommandLine.arguments[3].data(using: .utf8),
              let request = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw NSError(domain: "XCast", code: 10, userInfo: [NSLocalizedDescriptionKey: "invalid request"])
        }
        try focusWindow(request)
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
