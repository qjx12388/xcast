// Scope every action/capture to the supplied app, its Dock item or an exact Finder window.
import AppKit
import ApplicationServices
import ScreenCaptureKit

// ScreenCaptureKit's window filter requires an initialized AppKit connection.
_ = NSApplication.shared

func attr(_ e: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(e, name as CFString, &value) == .success ? value : nil
}
func string(_ e: AXUIElement, _ name: String) -> String { attr(e, name) as? String ?? "" }
func nodes(_ e: AXUIElement, _ depth: Int = 0) -> [AXUIElement] {
    guard depth < 18 else { return [] }
    return [e] + (attr(e, kAXChildrenAttribute) as? [AXUIElement] ?? []).flatMap { nodes($0, depth + 1) }
}
func frame(_ e: AXUIElement) -> CGRect {
    var position = CGPoint.zero, size = CGSize.zero
    if let value = attr(e, kAXPositionAttribute), CFGetTypeID(value) == AXValueGetTypeID() {
        AXValueGetValue(unsafeBitCast(value, to: AXValue.self), .cgPoint, &position)
    }
    if let value = attr(e, kAXSizeAttribute), CFGetTypeID(value) == AXValueGetTypeID() {
        AXValueGetValue(unsafeBitCast(value, to: AXValue.self), .cgSize, &size)
    }
    return CGRect(origin: position, size: size)
}
func require(_ value: Bool, _ message: String) {
    if !value { fputs("\(message)\n", stderr); exit(1) }
}
let args = CommandLine.arguments
require(args.count >= 3, "Usage: system-window PID state|menu|dock|dock-quit|capture-window|capture-dock [LABEL|WINDOW_ID OUTPUT]")
guard let pid = Int32(args[1]), let running = NSRunningApplication(processIdentifier: pid) else { fputs("PID unavailable\n", stderr); exit(2) }
let session = CGSessionCopyCurrentDictionary() as? [String: Any] ?? [:]
require(session["CGSSessionScreenIsLocked"] as? Bool != true && session["kCGSSessionScreenIsLocked"] as? Bool != true, "Session locked")
require(AXIsProcessTrusted(), "Accessibility unavailable")
let app = AXUIElementCreateApplication(pid)
let windows = attr(app, kAXWindowsAttribute) as? [AXUIElement] ?? []
let menu = attr(app, kAXMenuBarAttribute).map { unsafeBitCast($0, to: AXUIElement.self) }
// The system Apple menu contains the user's recent documents; never traverse it.
let appMenus = (running.bundleIdentifier == "dev.xcast.XCast" ? menu : nil).map { (attr($0,kAXChildrenAttribute) as? [AXUIElement] ?? []).dropFirst().flatMap { nodes($0) } } ?? []
let operation = args[2]
if operation.hasPrefix("capture-") { require(CGPreflightScreenCaptureAccess(), "Screen capture unavailable") }
if operation == "state" {
    let values: [String: Any] = [
        "pid": pid, "hidden": running.isHidden, "active": running.isActive,
        "bundle": running.bundleURL?.path ?? "", "windows": windows.map {
            ["title": string($0, kAXTitleAttribute), "minimized": attr($0, kAXMinimizedAttribute) as? Bool ?? false,
             "main": attr($0, kAXMainAttribute) as? Bool ?? false, "frame": [frame($0).minX,frame($0).minY,frame($0).width,frame($0).height]] as [String: Any]
        },
        "menus": appMenus.filter { string($0, kAXRoleAttribute) == kAXMenuItemRole }.map {
            ["title": string($0, kAXTitleAttribute), "enabled": attr($0,kAXEnabledAttribute) as? Bool ?? false,
             "key": string($0,kAXMenuItemCmdCharAttribute)] as [String: Any]
        }
    ]
    print(String(data: try JSONSerialization.data(withJSONObject: values, options: [.sortedKeys]), encoding: .utf8)!)
} else if operation == "activate" {
    require(running.activate(options: [.activateAllWindows]), "Activate failed")
} else if operation == "terminate" {
    require(running.terminate(), "Termination request failed")
} else if operation == "menu" {
    require(args.count == 4, "Menu title required")
    let matches = appMenus.filter { string($0,kAXTitleAttribute) == args[3] && string($0,kAXRoleAttribute) == kAXMenuItemRole }
    require(matches.count == 1, "Expected one menu item: \(args[3]); found \(matches.count)")
    require(AXUIElementPerformAction(matches[0], kAXPressAction as CFString) == .success, "Menu press failed")
} else if operation == "dock" || operation == "dock-quit" || operation == "capture-dock" {
    guard let dock = NSRunningApplication.runningApplications(withBundleIdentifier:"com.apple.dock").first else { fatalError("Dock unavailable") }
    let root = AXUIElementCreateApplication(dock.processIdentifier)
    let matches = nodes(root).filter { e in
        guard string(e,kAXSubroleAttribute) == "AXApplicationDockItem", let value = attr(e,kAXURLAttribute) as? URL else { return false }
        return value.standardizedFileURL == running.bundleURL?.standardizedFileURL
    }
    require(matches.count == 1, "Expected exactly one Dock item for exact bundle; found \(matches.count)")
    let item = matches[0]
    if operation == "dock" {
        require(AXUIElementPerformAction(item,kAXPressAction as CFString) == .success,"Dock press failed")
    } else if operation == "dock-quit" {
        require(AXUIElementPerformAction(item,kAXShowMenuAction as CFString) == .success,"Dock menu unavailable")
        var quit: AXUIElement?
        for _ in 0..<30 {
            quit = nodes(root).first { ["Quit","退出","終了"].contains(string($0,kAXTitleAttribute)) && string($0,kAXRoleAttribute) == kAXMenuItemRole }
            if quit != nil { break }; Thread.sleep(forTimeInterval: 0.1)
        }
        require(quit != nil,"Dock Quit menu item missing")
        require(AXUIElementPerformAction(quit!,kAXPressAction as CFString) == .success,"Dock Quit press failed")
    } else {
        require(args.count == 4, "Output required")
        let region = frame(item)
        require(region.width > 0 && region.height > 0, "Dock item not visible")
        Task { @MainActor in
            do {
                let content = try await SCShareableContent.excludingDesktopWindows(true,onScreenWindowsOnly:true)
                guard let display = content.displays.first(where:{$0.frame.contains(region)}) else { fatalError("Dock off screen") }
                let owned = content.windows.filter { $0.owningApplication?.processID == dock.processIdentifier && $0.frame.intersects(region) }
                require(!owned.isEmpty, "Dock hidden; no owned pixels")
                let config = SCStreamConfiguration()
                config.sourceRect = region.offsetBy(dx:-display.frame.minX,dy:-display.frame.minY)
                config.width = Int(ceil(region.width * 2)); config.height = Int(ceil(region.height * 2)); config.showsCursor = false
                config.colorSpaceName = CGColorSpace.sRGB
                let image = try await SCScreenshotManager.captureImage(contentFilter:SCContentFilter(display:display,including:owned),configuration:config)
                try NSBitmapImageRep(cgImage:image).representation(using:.png,properties:[:])!.write(to:URL(fileURLWithPath:args[3]))
                exit(0)
            } catch { fputs("\(error)\n",stderr);exit(1) }
        }
        RunLoop.main.run()
    }
} else if operation == "capture-window" || operation == "capture-title" {
    require(args.count == 5, "Exact window ID and output required")
    let windowID = UInt32(args[3])
    require(operation == "capture-title" || windowID != nil, "Invalid window ID")
    Task { @MainActor in
        do {
            let content = try await SCShareableContent.excludingDesktopWindows(true,onScreenWindowsOnly:true)
            let matches = content.windows.filter { $0.owningApplication?.processID == pid && (operation == "capture-title" ? $0.title == args[3] : $0.windowID == windowID) }
            require(matches.count == 1, "Exact visible window unavailable or ambiguous")
            let window = matches[0]
            let config = SCStreamConfiguration()
            config.width = Int(window.frame.width); config.height = Int(window.frame.height);config.showsCursor = false
            config.colorSpaceName = CGColorSpace.sRGB
            let image = try await SCScreenshotManager.captureImage(contentFilter:SCContentFilter(desktopIndependentWindow:window),configuration:config)
            try NSBitmapImageRep(cgImage:image).representation(using:.png,properties:[:])!.write(to:URL(fileURLWithPath:args[4]))
            exit(0)
        } catch { fputs("\(error)\n",stderr);exit(1) }
    }
    RunLoop.main.run()
} else { fatalError("Unknown operation") }
