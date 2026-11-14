// Inspect and invoke accessibility actions only inside the supplied process.
import AppKit
import ApplicationServices
import Carbon

let args = CommandLine.arguments
let session = CGSessionCopyCurrentDictionary() as? [String: Any]
let screenLocked = (session?["CGSSessionScreenIsLocked"] as? Bool) == true ||
    (session?["kCGSSessionScreenIsLocked"] as? Bool) == true
if args.count == 2 && (args[1] == "--check" || args[1] == "--check-input") {
    let secureInput = args[1] == "--check-input" && IsSecureEventInputEnabled()
    print("AXIsProcessTrusted=\(AXIsProcessTrusted()) screenLocked=\(screenLocked)")
    if args[1] == "--check-input" { print("secureInput=\(secureInput)") }
    if screenLocked { fputs("macOS session is locked; unlock the screen before running window acceptance.\n", stderr) }
    if !AXIsProcessTrusted() { fputs("Accessibility permission denied for native-ax.\n", stderr) }
    if secureInput { fputs("Secure Keyboard Entry is active; disable it in the owning application before running keyboard acceptance.\n", stderr) }
    exit(AXIsProcessTrusted() && !screenLocked && !secureInput ? 0 : 2)
}
guard args.count >= 2, let pid = Int32(args[1]) else { fatalError("PID [press LABEL]") }
guard !screenLocked else {
    fputs("macOS session is locked; unlock the screen before running window acceptance.\n", stderr)
    exit(2)
}
guard AXIsProcessTrusted() else {
    fputs("Accessibility permission denied for native-ax; grant the calling terminal or automation host Accessibility access in System Settings.\n", stderr)
    exit(2)
}
let app = AXUIElementCreateApplication(pid)
func attr(_ node: AXUIElement, _ key: String) -> CFTypeRef? {
    var result: CFTypeRef?
    AXUIElementCopyAttributeValue(node, key as CFString, &result)
    return result
}
var rows: [[String: Any]] = []
var pressed = false
let operation = args.count > 2 ? args[2] : "dump"
func walk(_ node: AXUIElement, _ depth: Int) {
    if depth > 30 { return }
    let role = attr(node, kAXRoleAttribute) as? String ?? ""
    let title = attr(node, kAXTitleAttribute) as? String ?? ""
    let description = attr(node, kAXDescriptionAttribute) as? String ?? ""
    let rawValue: Any = attr(node, kAXValueAttribute) ?? "" as CFString
    // Native date pickers and other AppKit controls can return non-JSON AX values.
    let value: Any = JSONSerialization.isValidJSONObject([rawValue]) ? rawValue : String(describing: rawValue)
    let identifier = attr(node, kAXIdentifierAttribute) as? String ?? ""
    let subrole = attr(node, kAXSubroleAttribute) as? String ?? ""
    var names: CFArray?
    AXUIElementCopyActionNames(node, &names)
    var position = CGPoint.zero
    var size = CGSize.zero
    if let raw = attr(node, kAXPositionAttribute), CFGetTypeID(raw) == AXValueGetTypeID() {
        AXValueGetValue(unsafeBitCast(raw, to: AXValue.self), .cgPoint, &position)
    }
    if let raw = attr(node, kAXSizeAttribute), CFGetTypeID(raw) == AXValueGetTypeID() {
        AXValueGetValue(unsafeBitCast(raw, to: AXValue.self), .cgSize, &size)
    }
    var selection = CFRange(location: 0, length: 0)
    let hasSelection = attr(node, kAXSelectedTextRangeAttribute).map { raw in
        CFGetTypeID(raw) == AXValueGetTypeID() &&
            AXValueGetValue(unsafeBitCast(raw, to: AXValue.self), .cfRange, &selection)
    } ?? false
    rows.append(["role": role, "title": title, "label": description, "value": value, "id": identifier, "subrole": subrole,
                 "help": attr(node, kAXHelpAttribute) as? String ?? "",
                 "focused": attr(node, kAXFocusedAttribute) as? Bool ?? false,
                 "selected": attr(node, kAXSelectedAttribute) as? Bool ?? false,
                 "actions": names as? [String] ?? [], "depth": depth,
                 "frame": [position.x, position.y, size.width, size.height]])
    if hasSelection { rows[rows.count - 1]["selection"] = [selection.location, selection.length] }
    if args.count >= 4 && !pressed && (title == args[3] || description == args[3] || identifier == args[3]) {
        switch operation {
        case "press": pressed = AXUIElementPerformAction(node, kAXPressAction as CFString) == .success
        case "set" where args.count == 5: pressed = AXUIElementSetAttributeValue(node, kAXValueAttribute as CFString, args[4] as CFString) == .success
        case "focus": pressed = AXUIElementSetAttributeValue(node, kAXFocusedAttribute as CFString, kCFBooleanTrue) == .success
        case "selection" where args.count == 6:
            if let start = Int(args[4]), let length = Int(args[5]), start >= 0, length >= 0 {
                var range = CFRange(location: start, length: length)
                if let value = AXValueCreate(.cfRange, &range) {
                    pressed = AXUIElementSetAttributeValue(node, kAXSelectedTextRangeAttribute as CFString, value) == .success
                }
            }
        case "hit":
            var hit: AXUIElement?
            let status = AXUIElementCopyElementAtPosition(AXUIElementCreateSystemWide(), Float(position.x + size.width / 2), Float(position.y + size.height / 2), &hit)
            var hitPID: pid_t = 0
            if let hit = hit { AXUIElementGetPid(hit, &hitPID) }
            pressed = status == .success && hitPID == pid && hit.map { attr($0, kAXIdentifierAttribute) as? String == identifier } == true
            if !pressed { fputs("Hit test \(identifier): status \(status.rawValue), returned \(hit.map { attr($0, kAXIdentifierAttribute) as? String ?? String(describing: attr($0, kAXRoleAttribute)) } ?? "nil")\n", stderr) }
        default: break
        }
    }
    for child in attr(node, kAXChildrenAttribute) as? [AXUIElement] ?? [] { walk(child, depth + 1) }
}
// Recent-document menus belong to the user, not to acceptance evidence.
var rawWindows: CFTypeRef?
let windowsStatus = AXUIElementCopyAttributeValue(app, kAXWindowsAttribute as CFString, &rawWindows)
guard windowsStatus == .success else {
    fputs("AXWindows query failed for PID \(pid): \(windowsStatus.rawValue)\n", stderr)
    exit(2)
}
for window in rawWindows as? [AXUIElement] ?? [] { walk(window, 0) }
if let window = attr(app, kAXFocusedWindowAttribute), CFGetTypeID(window) == AXUIElementGetTypeID() {
    let node = unsafeBitCast(window, to: AXUIElement.self)
    rows.append(["role":"FocusedWindow", "title":attr(node, kAXTitleAttribute) as? String ?? ""])
}
if let focused = attr(app, kAXFocusedUIElementAttribute), CFGetTypeID(focused) == AXUIElementGetTypeID() {
    let node = unsafeBitCast(focused, to: AXUIElement.self)
    rows.append(["role":"FocusedUIElement", "id":attr(node, kAXIdentifierAttribute) as? String ?? ""])
}
if args.count >= 4 {
    guard pressed else { fputs("AX \(operation) target unavailable\n", stderr); exit(1) }
} else {
    let data = try JSONSerialization.data(withJSONObject: rows, options: [.prettyPrinted, .sortedKeys])
    print(String(data: data, encoding: .utf8)!)
}
