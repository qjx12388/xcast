import AppKit
import ApplicationServices
import CoreGraphics
import Foundation

struct Expansion: Decodable { let keyword: String; let text: String }
struct Configuration: Decodable { let enabled: Bool; let excluded_apps: [String]; let snippets: [Expansion] }

// The matcher only retains the current ASCII token; no keystrokes are logged or persisted.
struct Matcher {
    var token = ""
    var snippets: [String: String] = [:]
    mutating func reset() { token = "" }
    mutating func accept(_ text: String, backspace: Bool = false) -> (Int, String)? {
        if backspace { if !token.isEmpty && token.count <= 64 { token.removeLast() }; return nil }
        if text == " " || text == "\t" || text == "\r" || text == "\n" {
            let keyword = token
            reset()
            return snippets[keyword].map { (keyword.count, $0) }
        }
        guard text.utf8.count == 1, let c = text.utf8.first, c >= 33, c <= 126 else { reset(); return nil }
        // An overlong word must not match a keyword suffix after truncation.
        if token.count <= 64 { token += text }
        return nil
    }
}

let marker: Int64 = 0x5843415354455850
var matcher = Matcher()
var config = Configuration(enabled: false, excluded_apps: [], snippets: [])
var blocked = true
var focused: AXUIElement?
var tap: CFMachPort?
struct Insertion {
    let units: [UniChar]
    var offset = 0
    var deferred: [CGEvent] = []
}
var insertion: Insertion?
var focusFailureSince: Date?

func cancelInsertion() { insertion = nil; matcher.reset(); focusFailureSince = nil }

// A busy editor can time out an AX query while consuming our Unicode events.
// Stop posting immediately, then resume only after validating the same field.
func focusUnavailable() {
    blocked = true
    matcher.reset()
    if insertion == nil { focused = nil; return }
    if focusFailureSince == nil { focusFailureSince = Date() }
    if Date().timeIntervalSince(focusFailureSince!) >= 1 {
        cancelInsertion(); focused = nil
        emit(["status": "Text Expansion insertion stopped: focused field unavailable"])
    }
}

func emit(_ value: [String: Any]) {
    if let data = try? JSONSerialization.data(withJSONObject: value, options: [.sortedKeys]) {
        FileHandle.standardOutput.write(data); FileHandle.standardOutput.write(Data([10]))
    }
}
func permissions() -> [String: Bool] {
    ["accessibility": AXIsProcessTrusted(), "inputMonitoring": CGPreflightListenEventAccess()]
}

func refreshFocus() {
    guard config.enabled, let app = NSWorkspace.shared.frontmostApplication,
          !config.excluded_apps.contains(app.bundleIdentifier ?? "") else {
        blocked = true; focused = nil; cancelInsertion(); return
    }
    let axApp = AXUIElementCreateApplication(app.processIdentifier)
    AXUIElementSetMessagingTimeout(axApp, 0.05)
    var value: CFTypeRef?
    let focusResult = AXUIElementCopyAttributeValue(axApp, kAXFocusedUIElementAttribute as CFString, &value)
    guard focusResult == .success,
          let value = value, CFGetTypeID(value) == AXUIElementGetTypeID() else {
        focusUnavailable(); return
    }
    let field = unsafeBitCast(value, to: AXUIElement.self)
    if focused == nil || !CFEqual(focused!, field) { cancelInsertion(); focused = field }
    AXUIElementSetMessagingTimeout(field, 0.05)
    var role: CFTypeRef?; var subrole: CFTypeRef?
    let result = AXUIElementCopyAttributeValue(field, kAXRoleAttribute as CFString, &role)
    let subresult = AXUIElementCopyAttributeValue(field, kAXSubroleAttribute as CFString, &subrole)
    if result == .cannotComplete || subresult == .cannotComplete {
        focusUnavailable(); return
    }
    focusFailureSince = nil
    // AttributeUnsupported is normal for multiline text views; other AX failures block.
    blocked = result != .success || (subresult != .success && subresult != .attributeUnsupported)
        || (subrole as? String) == kAXSecureTextFieldSubrole
        || ![kAXTextFieldRole, kAXTextAreaRole, kAXComboBoxRole].contains(role as? String ?? "")
    if blocked { cancelInsertion() }
}

func postKey(_ code: CGKeyCode, _ down: Bool, proxy: CGEventTapProxy?) {
    guard let key = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down) else { return }
    key.flags = []; key.setIntegerValueField(.eventSourceUserData, value: marker)
    if let proxy = proxy { key.tapPostEvent(proxy) } else { post(key) }
}
func replace(_ count: Int, _ text: String, delimiter: CGEvent, proxy: CGEventTapProxy?, deferred: [CGEvent] = []) {
    guard let delimiter = delimiter.copy() else { return }
    for _ in 0..<count { postKey(51, true, proxy: proxy); postKey(51, false, proxy: proxy) }
    insertion = Insertion(units: Array(text.utf16), deferred: [delimiter] + deferred)
}

func post(_ event: CGEvent) {
    event.setIntegerValueField(.eventSourceUserData, value: marker)
    event.post(tap: .cgSessionEventTap)
}

func advanceInsertion() {
    guard !blocked, var pending = insertion else { return }
    // Bound the number of event pairs: tiny chunks repeatedly
    // relayout long paragraphs in AppKit, while synchronous bursts overflow the
    // session queue. Post one surrogate-safe block per tick outside the tap.
    if pending.offset < pending.units.count {
        var end = min(pending.offset + 4096, pending.units.count)
        if end < pending.units.count && (0xD800...0xDBFF).contains(pending.units[end - 1]) { end -= 1 }
        let part = Array(pending.units[pending.offset..<end])
        for down in [true, false] {
            guard let event = CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: down) else {
                cancelInsertion(); return
            }
            event.flags = []
            event.keyboardSetUnicodeString(stringLength: part.count, unicodeString: part)
            post(event)
        }
        pending.offset = end
        insertion = pending
        return
    }
    // Preserve native delimiter flags and replay subsequent keyboard input in
    // order. Mouse/focus changes cancel instead of injecting into another field.
    if !pending.deferred.isEmpty {
        let next = pending.deferred.removeFirst()
        if next.type == .keyDown, let (count, text) = matchKey(next) {
            replace(count, text, delimiter: next, proxy: nil, deferred: pending.deferred)
            return
        }
        post(next)
        insertion = pending
        return
    }
    insertion = nil
}

func matchKey(_ event: CGEvent) -> (Int, String)? {
    guard !event.flags.contains(.maskCommand), !event.flags.contains(.maskControl),
          !event.flags.contains(.maskAlternate), event.getIntegerValueField(.keyboardEventAutorepeat) == 0 else {
        matcher.reset(); return nil
    }
    if event.getIntegerValueField(.keyboardEventKeycode) == 51 { return matcher.accept("", backspace: true) }
    var length = 0; var units = [UniChar](repeating: 0, count: 64)
    event.keyboardGetUnicodeString(maxStringLength: units.count, actualStringLength: &length, unicodeString: &units)
    return matcher.accept(String(utf16CodeUnits: units, count: min(length, units.count)))
}

let callback: CGEventTapCallBack = { proxy, type, event, _ in
    if type == .tapDisabledByTimeout || type == .tapDisabledByUserInput {
        cancelInsertion(); if let tap = tap { CGEvent.tapEnable(tap: tap, enable: true) }
        return Unmanaged.passUnretained(event)
    }
    if event.getIntegerValueField(.eventSourceUserData) == marker { return Unmanaged.passUnretained(event) }
    guard type == .keyDown || type == .keyUp else { cancelInsertion(); return Unmanaged.passUnretained(event) }
    if insertion != nil {
        // The delimiter down event is first in the replay queue; its original
        // key-up and any following input are retained rather than interleaved.
        if insertion!.deferred.count < 256, let copy = event.copy() {
            insertion!.deferred.append(copy)
            return nil
        }
        cancelInsertion()
        emit(["status": "Text Expansion insertion cancelled: input queue full"])
        return Unmanaged.passUnretained(event)
    }
    guard type == .keyDown else { return Unmanaged.passUnretained(event) }
    guard !blocked, config.enabled else {
        matcher.reset(); return Unmanaged.passUnretained(event)
    }
    if let (count, expansion) = matchKey(event) {
        replace(count, expansion, delimiter: event, proxy: proxy)
        if insertion != nil { return nil }
    }
    return Unmanaged.passUnretained(event)
}

let args = CommandLine.arguments
if args.contains("--self-test") {
    var m = Matcher(snippets: [";hi": "你好 👋", ";long": String(repeating: "😀", count: 30)])
    for c in ";hi" { _ = m.accept(String(c)) }
    assert(m.accept(" ")?.1 == "你好 👋")
    assert(m.accept(" ") == nil)
    for c in "x;hi" { _ = m.accept(String(c)) }; assert(m.accept("\n") == nil)
    for c in ";hix" { _ = m.accept(String(c)) }; _ = m.accept("", backspace: true)
    assert(m.accept("\t")?.0 == 3)
    for c in String(repeating: "x", count: 80) + ";hi" { _ = m.accept(String(c)) }
    for _ in 0..<80 { _ = m.accept("", backspace: true) }
    assert(m.accept(" ") == nil)
    for c in ";hi" { _ = m.accept(String(c)) }; m.reset(); assert(m.accept(" ") == nil)
    _ = m.accept("中"); assert(m.token.isEmpty)
    insertion = Insertion(units: [65])
    focusUnavailable()
    assert(blocked && insertion != nil)
    advanceInsertion() // An unverified field must receive no injected events.
    assert(insertion?.offset == 0)
    focusFailureSince = Date(timeIntervalSinceNow: -2)
    focusUnavailable()
    assert(insertion == nil && focused == nil)
    print("PASS: keyword, delimiters, boundary, backspace, overflow, reset, Unicode expansion, AX pause and deadline")
} else if args.contains("--permissions") {
    emit(permissions())
} else if args.contains("--request-permissions") {
    _ = AXIsProcessTrustedWithOptions([kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary)
    _ = CGRequestListenEventAccess()
    emit(permissions())
} else {
    let grants = permissions()
    guard grants.values.allSatisfy({ $0 }) else {
        emit(["status": "Text Expansion needs Accessibility and Input Monitoring. Grant access in System Settings, then retry Enable."])
        exit(2)
    }
    let mask = (1 << CGEventType.keyDown.rawValue) | (1 << CGEventType.keyUp.rawValue) | (1 << CGEventType.leftMouseDown.rawValue)
        | (1 << CGEventType.rightMouseDown.rawValue) | (1 << CGEventType.otherMouseDown.rawValue)
    tap = CGEvent.tapCreate(tap: .cgSessionEventTap, place: .headInsertEventTap, options: .defaultTap,
                           eventsOfInterest: CGEventMask(mask), callback: callback, userInfo: nil)
    guard let activeTap = tap else { emit(["status": "Text Expansion event tap unavailable. Check macOS permissions."]); exit(2) }
    let source = CFMachPortCreateRunLoopSource(kCFAllocatorDefault, activeTap, 0)
    CFRunLoopAddSource(CFRunLoopGetMain(), source, .commonModes)
    CGEvent.tapEnable(tap: activeTap, enable: true)
    NSWorkspace.shared.notificationCenter.addObserver(forName: NSWorkspace.didActivateApplicationNotification, object: nil, queue: .main) { _ in
        blocked = true; focused = nil; cancelInsertion(); refreshFocus()
    }
    Timer.scheduledTimer(withTimeInterval: 0.1, repeats: true) { _ in refreshFocus() }
    Timer.scheduledTimer(withTimeInterval: 0.005, repeats: true) { _ in advanceInsertion() }
    // A dedicated stdin reader keeps config parsing out of the event tap callback.
    DispatchQueue.global().async {
        while let line = readLine() {
            guard line.utf8.count <= 8 * 1_048_576, let data = line.data(using: .utf8),
                  let value = try? JSONDecoder().decode(Configuration.self, from: data), value.snippets.count <= 1000 else { continue }
            DispatchQueue.main.async {
                config = value
                matcher.snippets = Dictionary(value.snippets.map { ($0.keyword, $0.text) }, uniquingKeysWith: { _, new in new })
                cancelInsertion(); refreshFocus()
                emit(["status": value.enabled ? "Text Expansion active · local only" : "Text Expansion paused"])
            }
        }
        exit(0) // Parent closed its pipe: never keep observing keys as an orphan.
    }
    emit(["ready": true])
    CFRunLoopRun()
}
