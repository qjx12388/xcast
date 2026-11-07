// Real AppKit editor and CGEvent input for the isolated A7 acceptance script.
import AppKit
import Carbon

let args = CommandLine.arguments
if args[1] == "sources" {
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
    for raw in args.dropFirst(2) {
        guard let code = CGKeyCode(raw) else { exit(2) }
        for down in [true, false] {
            let event = CGEvent(keyboardEventSource: source, virtualKey: code, keyDown: down)!
            event.flags = []
            event.post(tap: .cghidEventTap)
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
            event.post(tap: .cghidEventTap)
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
} else {
    class Observer: NSObject, NSTextViewDelegate, NSTextFieldDelegate {
        func save(_ value: String) { try? value.write(toFile: CommandLine.arguments[2], atomically: true, encoding: .utf8) }
        func textDidChange(_ notification: Notification) { if let field = notification.object as? NSTextView { save(field.string) } }
        func controlTextDidChange(_ notification: Notification) { if let field = notification.object as? NSTextField { save(field.stringValue) } }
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
    if args.contains("--secure") {
        let field = NSSecureTextField(frame: NSRect(x: 24, y: 180, width: 600, height: 30))
        field.delegate = observer
        window.contentView!.addSubview(field)
        window.makeKeyAndOrderFront(nil)
        window.makeFirstResponder(field)
    } else {
        let field = NSTextView(frame: window.contentView!.bounds)
        field.delegate = observer
        window.contentView = field
        window.makeKeyAndOrderFront(nil)
        window.makeFirstResponder(field)
    }
    observer.save("")
    app.activate(ignoringOtherApps: true)
    app.run()
}
