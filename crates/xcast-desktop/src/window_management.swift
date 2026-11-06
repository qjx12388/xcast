import AppKit
import ApplicationServices
import Foundation

// Spaces are not exposed by a public AppKit API.  Resolve the small subset of
// the CoreGraphics Space API we need at runtime so older macOS versions can
// safely fall back to the screen-based desktop model.  Extensions never get
// this connection or the private identifiers; they only see opaque IDs.
private typealias MainConnection = @convention(c) () -> UInt32
private typealias CopySpaces = @convention(c) (UInt32) -> Unmanaged<CFArray>?
private typealias MoveWindow = @convention(c) (UInt32, UInt32, UInt64) -> Int32
// CGSGetWindowWorkspace has an unstable ABI (on current systems it is an
// out-parameter API, not the two-argument UInt64 function).  Use the
// SkyLight/CGS copy API instead.  Its published reverse-engineered ABI is
// SLSCopySpacesForWindows(connection, selector, window_list), where selector
// 7 is kCGSAllSpacesMask (the same symbol is exported as CGS* on some hosts).
private typealias CopySpacesForWindows = @convention(c) (UInt32, UInt32, CFArray) -> Unmanaged<CFArray>?

private struct SpacesAPI {
    let connection: UInt32
    let spaces: [[String: Any]]
    let moveWindow: MoveWindow?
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
            let type = (entry["type"] as? NSNumber)?.intValue ?? 0
            result.append(["id": id, "display": displayID, "active": current?.uint64Value == id, "type": type])
        }
    }
    let move = dlsym(handle, "CGSMoveWindowToManagedSpace").map { unsafeBitCast($0, to: MoveWindow.self) }
    let windowSymbol = dlsym(handle, "SLSCopySpacesForWindows") ?? dlsym(handle, "CGSCopySpacesForWindows")
    let window = windowSymbol.map { unsafeBitCast($0, to: CopySpacesForWindows.self) }
    return SpacesAPI(connection: connection, spaces: result, moveWindow: move, spacesForWindow: window)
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

private func spaceID(for window: UInt32) -> String? {
    guard let api = spacesAPI(), let id = spaceIDs(for: window, api: api).first, id != 0 else { return nil }
    return "space:\(id)"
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
    guard let dictionary = window[kCGWindowBounds as String] as? NSDictionary,
          let bounds = CGRect(dictionaryRepresentation: dictionary),
          let elements = attribute(process, kAXWindowsAttribute as String) as? [AXUIElement] else { return nil }
    return elements.first { element in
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
        let process = AXUIElementCreateApplication(app.processIdentifier)
        guard let element = matchingElement(window, in: process),
              let origin = point(element), let dimensions = size(element), dimensions.width > 0, dimensions.height > 0 else { continue }
            let frame = CGRect(origin: origin, size: dimensions)
            guard let screen = NSScreen.screens.first(where: { $0.frame.intersects(frame) }) else { continue }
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

func setBounds(_ request: [String: Any]) throws {
    guard let id = request["id"] as? String,
          let parts = id.split(separator: ":").map(String.init) as [String]?,
          parts.count == 2, let pid = Int32(parts[0]), let number = UInt32(parts[1]),
          pid != ProcessInfo.processInfo.processIdentifier,
          pid != Int32(CommandLine.arguments[2]) else { throw NSError(domain: "XCast", code: 1, userInfo: [NSLocalizedDescriptionKey: "invalid window id"]) }
    let process = AXUIElementCreateApplication(pid)
    guard let window = visibleWindows().first(where: {
        ($0[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == pid &&
            ($0[kCGWindowNumber as String] as? NSNumber)?.uint32Value == number
    }), let element = matchingElement(window, in: process) else {
        throw NSError(domain: "XCast", code: 2, userInfo: [NSLocalizedDescriptionKey: "window no longer exists"])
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
    if let desktopID = request["desktopId"] as? String {
        if desktopID.hasPrefix("space:") {
            guard let id = UInt64(desktopID.dropFirst("space:".count)),
                  let api = spacesAPI() else {
                throw NSError(domain: "XCast", code: 12, userInfo: [NSLocalizedDescriptionKey: "desktop is unavailable"])
            }
            if !spaceIDs(for: number, api: api).contains(id) {
                guard let move = api.moveWindow,
                      api.spaces.contains(where: { ($0["id"] as? UInt64) == id }),
                      move(api.connection, number, id) == 0 else {
                    throw NSError(domain: "XCast", code: 13, userInfo: [NSLocalizedDescriptionKey: "window desktop change failed"])
                }
            }
        } else if !desktopID.hasPrefix("screen:") {
            throw NSError(domain: "XCast", code: 12, userInfo: [NSLocalizedDescriptionKey: "desktop is unavailable"])
        }
    }
    if request["bounds"] == nil {
        return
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
    if let position = bounds["position"] as? [String: Double] {
        guard var current = point(element) else { throw NSError(domain: "XCast", code: 4, userInfo: [NSLocalizedDescriptionKey: "window is not positionable"]) }
        if let x = position["x"] { current.x = x }
        if let y = position["y"] { current.y = y }
        guard let value = AXValueCreate(.cgPoint, &current), AXUIElementSetAttributeValue(element, kAXPositionAttribute as CFString, value) == .success else {
            throw NSError(domain: "XCast", code: 5, userInfo: [NSLocalizedDescriptionKey: "window position change failed"])
        }
    }
    if let requestedSize = bounds["size"] as? [String: Double] {
        guard var current = size(element) else { throw NSError(domain: "XCast", code: 6, userInfo: [NSLocalizedDescriptionKey: "window is not resizable"]) }
        if let width = requestedSize["width"] { current.width = width }
        if let height = requestedSize["height"] { current.height = height }
        guard let value = AXValueCreate(.cgSize, &current), AXUIElementSetAttributeValue(element, kAXSizeAttribute as CFString, value) == .success else {
            throw NSError(domain: "XCast", code: 7, userInfo: [NSLocalizedDescriptionKey: "window size change failed"])
        }
    }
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
                return ["id": "space:\(id)", "screenId": space["display"] as? String ?? "",
                        "active": space["active"] as? Bool ?? false,
                        "size": ["width": screen?.frame.width ?? 0, "height": screen?.frame.height ?? 0],
                        "type": spaceType]
            }
            break
        }
        let fullscreenScreens = Set(windows().compactMap { window -> String? in
            window["bounds"] as? String == "fullscreen" ? window["desktopId"] as? String : nil
        })
        result = NSScreen.screens.map { screen -> [String: Any] in
            let screenID = (screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.stringValue ?? "0"
            return ["id": "screen:\(screenID)", "screenId": screenID, "active": true,
                    "size": ["width": screen.frame.width, "height": screen.frame.height],
                    "type": fullscreenScreens.contains("screen:\(screenID)") ? "fullscreen" : "user"]
        }
    case "set":
        guard CommandLine.arguments.count == 4,
              let data = CommandLine.arguments[3].data(using: .utf8),
              let request = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw NSError(domain: "XCast", code: 10, userInfo: [NSLocalizedDescriptionKey: "invalid request"])
        }
        try setBounds(request)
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
