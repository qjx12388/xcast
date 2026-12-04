// Real AppKit editor and CGEvent input for the isolated A7 acceptance script.
import AppKit
import Carbon
import ScreenCaptureKit

let args = CommandLine.arguments
if args[1] == "input-check" {
    print("AXIsProcessTrusted=\(AXIsProcessTrusted()) postEventAccess=\(CGPreflightPostEventAccess()) secureInput=\(IsSecureEventInputEnabled())")
} else if args[1] == "capture-owned" || args[1] == "material-sample" {
    // Filter before capture; desktop rectangle screenshots can expose floating windows.
    let sample = args[1] == "material-sample"
    guard args.count >= (sample ? 4 : 5), let targetPID = Int32(args[2]),
          let backdropPID = Int32(args[3]), targetPID != backdropPID else { exit(2) }
    Task { @MainActor in
        do {
            let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
            let targets = content.windows.filter { $0.owningApplication?.processID == targetPID }
            let frame: CGRect
            if sample {
                guard let window = targets.first(where: { $0.windowLayer == 0 }) else { exit(1) }
                frame = CGRect(x: window.frame.minX + 200, y: window.frame.minY + 260, width: 350, height: 1)
                guard window.frame.contains(frame) else { exit(1) }
            } else if args.count > 5 {
                let values = args[5].split(separator: ",").compactMap { Double($0) }
                guard values.count == 4, values.allSatisfy({ $0.isFinite }),
                      values[2] > 0, values[3] > 0 else { exit(2) }
                frame = CGRect(x: values[0], y: values[1], width: values[2], height: values[3])
            } else {
                guard let window = targets.first(where: { $0.windowLayer == 0 }) else { exit(1) }
                frame = window.frame
            }
            guard let display = content.displays.first(where: { $0.frame.contains(frame) }),
                  let backdrop = content.windows.first(where: {
                      $0.owningApplication?.processID == backdropPID && $0.frame.contains(frame)
                  }) else { exit(1) }
            let owned = targets.filter { $0.frame.intersects(frame) }
            guard !owned.isEmpty else {
                fputs("No owned window intersects requested capture rectangle\n", stderr)
                exit(1)
            }
            func clearProbe() -> Bool {
                let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
                var targetAbove = false
                for window in windows {
                    guard let bounds = window[kCGWindowBounds as String] as? NSDictionary,
                          let rect = CGRect(dictionaryRepresentation: bounds), rect.intersects(frame),
                          (window[kCGWindowAlpha as String] as? Double ?? 1) > 0 else { continue }
                    let pid = (window[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value
                    if pid == backdropPID && rect.contains(frame) { return targetAbove }
                    guard pid == targetPID else {
                        fputs("Probe intersects foreign window (layer \(window[kCGWindowLayer as String] ?? -1))\n", stderr)
                        return false
                    }
                    if rect.contains(frame) { targetAbove = true }
                }
                return false
            }
            if sample && !clearProbe() { fputs("Probe occluded before capture\n", stderr); exit(1) }
            let filter = sample ? SCContentFilter(display: display, excludingWindows: [])
                                : SCContentFilter(display: display, including: owned + [backdrop])
            let config = SCStreamConfiguration()
            config.sourceRect = frame.offsetBy(dx: -display.frame.minX, dy: -display.frame.minY)
            guard let screen = NSScreen.screens.first(where: {
                ($0.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value == display.displayID
            }) else { exit(1) }
            // SCDisplay.width uses points on Retina; preserve native text rasterization.
            let scale = screen.backingScaleFactor
            guard scale.isFinite, scale >= 1, scale <= 4 else { exit(1) }
            config.colorSpaceName = CGColorSpace.sRGB
            config.width = Int((frame.width * scale).rounded())
            config.height = Int((frame.height * scale).rounded())
            config.showsCursor = false
            let image = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: config)
            guard image.width == config.width, image.height == config.height else {
                fputs("Capture dimensions mismatch: \(image.width)x\(image.height), expected \(config.width)x\(config.height)\n", stderr)
                exit(1)
            }
            let bitmap = NSBitmapImageRep(cgImage: image)
            if sample {
                guard clearProbe() else { fputs("Probe occluded after capture\n", stderr); exit(1) }
                var levels: [Double] = []
                for y in 0..<image.height {
                    for x in 0..<image.width {
                        guard let color = bitmap.colorAt(x: x, y: y)?.usingColorSpace(.sRGB) else { exit(1) }
                        levels.append(min(color.redComponent, color.greenComponent, color.blueComponent) * 255)
                    }
                }
                levels.sort()
                print(levels[levels.count / 2])
                exit(0)
            }
            guard let png = bitmap.representation(using: .png, properties: [:]) else { exit(1) }
            try png.write(to: URL(fileURLWithPath: args[4]), options: .atomic)
            print("PASS owned capture \(config.width)x\(config.height)")
            exit(0)
        } catch {
            fputs("Owned capture failed: \(error)\n", stderr)
            exit(1)
        }
    }
    RunLoop.main.run()
} else if args[1] == "backdrop" {
    // Cover every display with owned pixels before capturing translucent windows.
    let app = NSApplication.shared
    app.setActivationPolicy(.accessory)
    let colorFile = args.count > 2 ? args[2] : ""
    let windows = NSScreen.screens.map { screen -> NSWindow in
        let window = NSWindow(contentRect: screen.frame, styleMask: [.borderless],
                              backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.ignoresMouseEvents = true
        window.collectionBehavior = [.canJoinAllSpaces, .stationary, .ignoresCycle]
        window.backgroundColor = NSColor(srgbRed: 0.125, green: 0.125, blue: 0.125, alpha: 1)
        window.orderFrontRegardless()
        return window
    }
    let timer = Timer.scheduledTimer(withTimeInterval: 0.1, repeats: true) { _ in
        let light = (try? String(contentsOfFile: colorFile, encoding: .utf8)) == "light"
        let level = light ? 0.8 : 0.125
        for window in windows {
            window.backgroundColor = NSColor(srgbRed: level, green: level, blue: level, alpha: 1)
        }
    }
    RunLoop.main.add(timer, forMode: .common)
    print("READY backdrop \(windows.count) screens")
    fflush(stdout)
    app.run()
} else if args[1] == "sources" {
    let sources = TISCreateInputSourceList(nil, false).takeRetainedValue() as! [TISInputSource]
    for source in sources {
        let id = unsafeBitCast(TISGetInputSourceProperty(source, kTISPropertyInputSourceID), to: CFString.self) as String
        print(id)
    }
} else if args[1] == "separate-spaces" {
    print(NSScreen.screensHaveSeparateSpaces ? "true" : "false")
} else if args[1] == "screens" {
    let screens = NSScreen.screens.map { screen -> [String: Any] in
        let number = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as! NSNumber
        let frame = CGDisplayBounds(number.uint32Value)
        let uuid = CGDisplayCreateUUIDFromDisplayID(number.uint32Value)!.takeUnretainedValue()
        let identifier = CFUUIDCreateString(nil, uuid)! as String
        return ["id": number, "x": frame.minX, "y": frame.minY,
                "width": frame.width, "height": frame.height, "scale": screen.backingScaleFactor,
                "uuid": identifier]
    }
    FileHandle.standardOutput.write(try! JSONSerialization.data(withJSONObject: screens))
} else if args[1] == "ime-windows" {
    let pids = Set(NSWorkspace.shared.runningApplications.filter {
        $0.bundleIdentifier == "com.apple.inputmethod.SCIM"
    }.map { $0.processIdentifier })
    let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
    let ids = windows.filter {
        pids.contains(($0[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value ?? -1)
    }.compactMap { $0[kCGWindowNumber as String] as? NSNumber }
    FileHandle.standardOutput.write(try! JSONSerialization.data(withJSONObject: ids))
} else if args[1] == "source" {
    func identifier(_ source: TISInputSource) -> String {
        unsafeBitCast(TISGetInputSourceProperty(source, kTISPropertyInputSourceID), to: CFString.self) as String
    }
    if args.count == 2 {
        print(identifier(TISCopyCurrentKeyboardInputSource().takeRetainedValue()))
    } else {
        let sources = TISCreateInputSourceList(nil, false).takeRetainedValue() as! [TISInputSource]
        guard let source = sources.first(where: { identifier($0) == args[2] }), TISSelectInputSource(source) == noErr else { exit(1) }
    }
} else if args[1] == "key-code" {
    let source = CGEventSource(stateID: .hidSystemState)
    for raw in args.dropFirst(2) where raw != "--session-tap" {
        guard let code = CGKeyCode(raw) else { exit(2) }
        for down in [true, false] {
            let event = CGEvent(keyboardEventSource: source, virtualKey: code, keyDown: down)!
            event.flags = []
            event.post(tap: args.contains("--session-tap") ? .cgSessionEventTap : .cghidEventTap)
        }
        usleep(100_000)
    }
} else if args[1] == "type" {
    let source = CGEventSource(stateID: .hidSystemState)
    for char in args[2] {
        let text = String(char)
        let code: CGKeyCode = text == " " ? 49 : text == "\n" ? 36 : text == "\t" ? 48 : 0
        for down in [true, false] {
            let event = CGEvent(keyboardEventSource: source, virtualKey: code, keyDown: down)!
            event.flags = []
            let units = Array(text.utf16)
            event.keyboardSetUnicodeString(stringLength: units.count, unicodeString: units)
            event.post(tap: args.contains("--session-tap") ? .cgSessionEventTap : .cghidEventTap)
        }
        usleep(args.contains("--burst") ? 10_000 : 70_000)
    }
} else if args[1] == "move-point" {
    guard args.count >= 4, let x = Double(args[2]), let y = Double(args[3]) else { exit(2) }
    // Use the combined session source so AppKit sees the same modifier state
    // as the System Events process that opened the menu.  A nil source can
    // carry the flag in the event payload but NSMenu may discard it while
    // tracking an alternate item, which closes the menu before the tooltip
    // window appears.
    let source = CGEventSource(stateID: .combinedSessionState)
    // For alternate-menu hover, the caller keeps System Events' real Option
    // key held throughout this command. Do not synthesize a second keyDown in
    // another process: AppKit can dismiss the tracked menu on that transition.
    let event = CGEvent(mouseEventSource: source, mouseType: .mouseMoved,
                        mouseCursorPosition: CGPoint(x: x, y: y), mouseButton: .left)!
    // Carry the modifier on the hover event as well as the key stream. This
    // keeps AppKit's alternate state active while the menu is tracking the
    // synthetic pointer movement.
    if args.contains("--option") { event.flags = .maskAlternate }
    event.post(tap: .cghidEventTap)
} else if args[1] == "click-window" || args[1] == "click-window-id" || args[1] == "move-window" || args[1] == "move-window-id" || args[1] == "scroll-window-id" {
    let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
    guard let window = windows.first(where: {
        if args[1].hasSuffix("-id") { return ($0[kCGWindowNumber as String] as? UInt32) == UInt32(args[2]) }
        return ($0[kCGWindowOwnerPID as String] as? Int32) == Int32(args[2]) && (args.contains("--any-layer") || ($0[kCGWindowLayer as String] as? Int) == 0)
    }),
          let bounds = window[kCGWindowBounds as String] as? NSDictionary,
          let frame = CGRect(dictionaryRepresentation: bounds) else { exit(1) }
    let point = CGPoint(x: frame.minX + Double(args[3])!, y: frame.minY + Double(args[4])!)
    if args[1] == "scroll-window-id" {
        guard args.count == 6, let delta = Int32(args[5]) else { exit(2) }
        let event = CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: delta, wheel2: 0, wheel3: 0)!
        event.location = point
        event.post(tap: .cghidEventTap)
        // Posting is asynchronous; allow delivery before the source process exits.
        usleep(100_000)
        exit(0)
    }
    let types: [CGEventType] = args[1].hasPrefix("move-window") ? [.mouseMoved] : [.leftMouseDown, .leftMouseUp]
    for type in types {
        CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point, mouseButton: .left)?.post(tap: .cghidEventTap)
        // CGEvent posting is asynchronous; zero-duration clicks can be dropped by AppKit.
        if type == .leftMouseDown { usleep(80_000) }
    }
} else if args[1] == "window" {
    let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
    guard let window = windows.first(where: { ($0[kCGWindowOwnerPID as String] as? Int32) == Int32(args[2]) && (args.contains("--any-layer") || ($0[kCGWindowLayer as String] as? Int) == 0) }),
          let id = window[kCGWindowNumber as String] else { exit(1) }
    print(id)
} else if args[1] == "activate" {
    guard args.count >= 3, let pid = Int32(args[2]) else { exit(2) }
    let ok = NSRunningApplication(processIdentifier: pid)?.activate(options: .activateIgnoringOtherApps) ?? false
    exit(ok ? 0 : 1)
} else {
    class Observer: NSObject, NSApplicationDelegate, NSTextViewDelegate, NSTextFieldDelegate {
        weak var window: NSWindow?
        weak var field: NSView?
        func save(_ value: String) { try? value.write(toFile: CommandLine.arguments[2], atomically: true, encoding: .utf8) }
        func textDidChange(_ notification: Notification) { if let field = notification.object as? NSTextView { save(field.string) } }
        func controlTextDidChange(_ notification: Notification) { if let field = notification.object as? NSTextField { save(field.stringValue) } }
        func applicationDidFinishLaunching(_ notification: Notification) {
            NSApp.activate(ignoringOtherApps: true)
            window?.makeKeyAndOrderFront(nil)
            if let field {
                window?.makeFirstResponder(field)
            }
        }
    }
    let app = NSApplication.shared
    app.setActivationPolicy(.regular)
    // NSTextView routes Command-V through the Edit menu in a normal macOS app.
    let menu = NSMenu()
    let editItem = NSMenuItem(title: "Edit", action: nil, keyEquivalent: "")
    let edit = NSMenu(title: "Edit")
    for (title, action, key) in [("Cut", "cut:", "x"), ("Copy", "copy:", "c"), ("Paste", "paste:", "v"), ("Select All", "selectAll:", "a")] {
        edit.addItem(withTitle: title, action: Selector(action), keyEquivalent: key)
    }
    editItem.submenu = edit
    menu.addItem(editItem)
    app.mainMenu = menu
    let window = NSWindow(contentRect: NSRect(x: 200, y: 200, width: 660, height: 300), styleMask: [.titled, .closable], backing: .buffered, defer: false)
    window.title = "XCast isolated text expansion acceptance"
    let observer = Observer()
    observer.window = window
    app.delegate = observer
    if args.contains("--secure") {
        let field = NSSecureTextField(frame: NSRect(x: 24, y: 180, width: 600, height: 30))
        field.delegate = observer
        observer.field = field
        window.contentView!.addSubview(field)
        window.makeKeyAndOrderFront(nil)
        window.makeFirstResponder(field)
    } else {
        let field = NSTextView(frame: window.contentView!.bounds)
        field.delegate = observer
        observer.field = field
        window.contentView = field
        window.makeKeyAndOrderFront(nil)
        window.makeFirstResponder(field)
    }
    observer.save("")
    if args.contains("--stall-first-body") {
        var stalled = false
        NSEvent.addLocalMonitorForEvents(matching: [.keyDown]) { event in
            if !stalled && (event.characters?.utf16.count ?? 0) > 1000 {
                stalled = true
                fputs("owned-editor stall begin t=\(ProcessInfo.processInfo.systemUptime)\n", stderr)
                Thread.sleep(forTimeInterval: 1.5)
                fputs("owned-editor stall end t=\(ProcessInfo.processInfo.systemUptime)\n", stderr)
            }
            return event
        }
    }
    if args.contains("--diagnostic") {
        NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .keyUp]) { event in
            fputs("owned-editor key event: \(event.type == .keyDown ? "down" : "up") secureInput=\(IsSecureEventInputEnabled()) t=\(ProcessInfo.processInfo.systemUptime)\n", stderr)
            return event
        }
        Timer.scheduledTimer(withTimeInterval: 0.1, repeats: true) { _ in
            fputs("owned-editor active=\(app.isActive) keyWindow=\(window.isKeyWindow) firstResponderIsText=\(window.firstResponder is NSTextView) secureInput=\(IsSecureEventInputEnabled()) t=\(ProcessInfo.processInfo.systemUptime)\n", stderr)
        }
    }
    app.activate(ignoringOtherApps: true)
    app.run()
}
