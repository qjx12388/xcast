import AppKit
import ApplicationServices
import CoreGraphics
import Foundation
import Carbon

struct Expansion: Decodable { let keyword: String; let text: String; let revision: String; let requires_render: Bool }
struct Configuration: Decodable { let enabled: Bool; let excluded_apps: [String]; let snippets: [Expansion] }

// The matcher only retains the current token; no keystrokes are logged or persisted.
struct Matcher {
    var token = ""
    var snippets: [String: String] = [:]
    mutating func reset() { token = "" }
    mutating func accept(_ text: String, backspace: Bool = false) -> (Int, String, String)? {
        if backspace { if !token.isEmpty && token.unicodeScalars.count <= 64 { token.removeLast() }; return nil }
        if text == " " || text == "\t" || text == "\r" || text == "\n" {
            let keyword = token
            reset()
            return snippets[keyword].map { (keyword.count, $0, keyword) }
        }
        guard !text.isEmpty, text.unicodeScalars.allSatisfy({
            !CharacterSet.whitespacesAndNewlines.contains($0) &&
                (!CharacterSet.controlCharacters.contains($0) || $0.value == 0x200D)
        }) else { reset(); return nil }
        // Keep an overflow sentinel so an overlong word cannot match a suffix.
        if token.unicodeScalars.count <= 64 { token += text }
        return nil
    }
}

// Unicode deletion differs between editors; replace a verified AX UTF-16 range instead.
func requiresExactRange(_ keyword: String) -> Bool { !keyword.utf8.allSatisfy { $0 < 128 } }

func needsRenderer(_ keyword: String, snippets: [Expansion]) -> Bool {
    requiresExactRange(keyword) || (snippets.first { $0.keyword == keyword }?.requires_render ?? true)
}

func renderRequest(_ id: String, expansion: Expansion) -> [String: Any] {
    ["request_id": id, "keyword": expansion.keyword, "template": expansion.text, "revision": expansion.revision]
}

func usesKeyboardLayout() -> Bool {
    guard let source = TISCopyCurrentKeyboardInputSource()?.takeRetainedValue(),
          let type = TISGetInputSourceProperty(source, kTISPropertyInputSourceType) else { return false }
    return CFEqual(unsafeBitCast(type, to: CFString.self), kTISTypeKeyboardLayout)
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
var daemonMode = false
var insertionTimer: Timer?
var fallbackTimer: Timer?
var focusObserver: AXObserver?
var focusObserverSource: CFRunLoopSource?
var focusObserverPid: pid_t = 0
var focusRefreshScheduled = false
let maxFocusInitRetries = 3
var focusRetryCount = 0
var focusRetryPid: pid_t = 0
var focusRetryScheduled = false

func shouldSkipFocusQuery(frontmostPid: pid_t, parentPid: pid_t, selfPid: pid_t) -> Bool {
    frontmostPid <= 0 || frontmostPid == parentPid || frontmostPid == selfPid
}

func nextFocusRetryDelay(retryCount: Int, maxRetries: Int = maxFocusInitRetries) -> TimeInterval? {
    guard retryCount >= 0 && retryCount < maxRetries else { return nil }
    return 0.15 * Double(1 << retryCount)
}

func resetFocusRetries(for pid: pid_t = 0) {
    focusRetryCount = 0
    focusRetryPid = pid
}

func scheduleFocusRetryIfNeeded(for pid: pid_t) {
    guard daemonMode, config.enabled, insertion == nil, !focusRetryScheduled else { return }
    guard !shouldSkipFocusQuery(frontmostPid: pid, parentPid: getppid(), selfPid: ProcessInfo.processInfo.processIdentifier) else {
        return
    }
    if focusRetryPid != pid {
        focusRetryPid = pid
        focusRetryCount = 0
    }
    guard let delay = nextFocusRetryDelay(retryCount: focusRetryCount) else { return }
    focusRetryCount += 1
    focusRetryScheduled = true
    DispatchQueue.main.asyncAfter(deadline: .now() + delay) {
        focusRetryScheduled = false
        guard daemonMode, config.enabled, insertion == nil,
              NSWorkspace.shared.frontmostApplication?.processIdentifier == pid else { return }
        refreshFocus()
    }
}

func needsInsertionTimer(hasInsertion: Bool) -> Bool {
    hasInsertion
}

func needsFallbackTimer(hasInteractive: Bool, hasInsertion: Bool) -> Bool {
    hasInteractive || hasInsertion
}

func syncTimers() {
    guard daemonMode else { return }
    if needsInsertionTimer(hasInsertion: insertion != nil) {
        if insertionTimer == nil {
            insertionTimer = Timer.scheduledTimer(withTimeInterval: 0.005, repeats: true) { _ in
                advanceInsertion()
            }
        }
    } else {
        insertionTimer?.invalidate()
        insertionTimer = nil
    }
    if needsFallbackTimer(hasInteractive: interactive != nil, hasInsertion: insertion != nil) {
        if fallbackTimer == nil {
            fallbackTimer = Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { _ in
                if let pending = interactive {
                    let pid = NSWorkspace.shared.frontmostApplication?.processIdentifier
                    if !interactiveSafe(pending, requireFocus: pid == pending.pid) || (pid != pending.pid && pid != getppid()) {
                        cancelInteractive()
                    }
                }
                if insertion != nil {
                    refreshFocus()
                }
            }
        }
    } else {
        fallbackTimer?.invalidate()
        fallbackTimer = nil
    }
}

let axFocusCallback: AXObserverCallback = { _, _, _, _ in
    refreshFocus()
}

func detachFocusObserver() {
    if let source = focusObserverSource {
        CFRunLoopRemoveSource(CFRunLoopGetMain(), source, .commonModes)
        focusObserverSource = nil
    }
    focusObserver = nil
    focusObserverPid = 0
}

@discardableResult
func ensureFocusObserver(for pid: pid_t) -> Bool {
    guard daemonMode else { return false }
    if shouldSkipFocusQuery(frontmostPid: pid, parentPid: getppid(), selfPid: ProcessInfo.processInfo.processIdentifier) {
        detachFocusObserver()
        return false
    }
    if focusObserverPid == pid && focusObserver != nil {
        return true
    }
    detachFocusObserver()
    var observer: AXObserver?
    guard AXObserverCreate(pid, axFocusCallback, &observer) == .success, let observer = observer else {
        return false
    }
    let axApp = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(axApp, 0.05)
    let focusErr = AXObserverAddNotification(observer, axApp, kAXFocusedUIElementChangedNotification as CFString, nil)
    _ = AXObserverAddNotification(observer, axApp, kAXFocusedWindowChangedNotification as CFString, nil)
    guard focusErr == .success || focusErr == .notificationAlreadyRegistered else {
        return false
    }
    let source = AXObserverGetRunLoopSource(observer)
    CFRunLoopAddSource(CFRunLoopGetMain(), source, .commonModes)
    focusObserver = observer
    focusObserverSource = source
    focusObserverPid = pid
    return true
}

func scheduleCoalescedFocusRefresh() {
    guard daemonMode, config.enabled, !focusRefreshScheduled else { return }
    if let pid = NSWorkspace.shared.frontmostApplication?.processIdentifier,
       shouldSkipFocusQuery(frontmostPid: pid, parentPid: getppid(), selfPid: ProcessInfo.processInfo.processIdentifier) {
        return
    }
    focusRefreshScheduled = true
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) {
        focusRefreshScheduled = false
        refreshFocus()
    }
}
struct Interactive {
    let id: String
    let pid: pid_t
    let field: AXUIElement
    let keyword: String
    var delimiter: String
    let deadline: Date
    var value: String?
    var range: CFRange?
}
var interactive: Interactive?

enum InteractiveReply: Equatable { case ignore, cancel, text(String, Int?) }

func validCursor(_ offset: Int, in text: String) -> Bool {
    let units = Array(text.utf16)
    guard offset >= 0 && offset <= units.count else { return false }
    return offset == 0 || offset == units.count || !(0xD800...0xDBFF).contains(units[offset - 1]) || !(0xDC00...0xDFFF).contains(units[offset])
}

func replacement(_ value: String, start: Int, count: Int, text: String, delimiter: String) -> String? {
    let units = Array(value.utf16)
    guard start >= 0, count >= 0, start <= units.count, count <= units.count - start else { return nil }
    let result = Array(units[..<start]) + Array((text + delimiter).utf16) + Array(units[(start + count)...])
    return String(utf16CodeUnits: result, count: result.count)
}
func parseReply(_ object: [String: Any], id: String) -> InteractiveReply {
    guard object["request_id"] as? String == id else { return .ignore }
    if object["cancel"] as? Bool == true { return .cancel }
    guard let text = object["text"] as? String, text.utf16.count <= 16_384 else { return .cancel }
    guard let raw = object["cursor_utf16"], !(raw is NSNull) else { return .text(text, nil) }
    guard let number = raw as? NSNumber, CFGetTypeID(number) != CFBooleanGetTypeID(),
          !CFNumberIsFloatType(number), number.int64Value >= 0,
          number.uint64Value <= UInt64(Int.max) else { return .cancel }
    let offset = number.intValue
    guard validCursor(offset, in: text) else { return .cancel }
    return .text(text, offset)
}

func cancelInteractive() {
    guard let pending = interactive else { return }
    interactive = nil
    syncTimers()
    emit(["request_id": pending.id, "cancelled": true])
}

func axValue(_ field: AXUIElement) -> (String, CFRange)? {
    var raw: CFTypeRef?
    guard AXUIElementCopyAttributeValue(field, kAXValueAttribute as CFString, &raw) == .success,
          let value = raw as? String, value.utf8.count <= 1_048_576 else { return nil }
    raw = nil
    guard AXUIElementCopyAttributeValue(field, kAXSelectedTextRangeAttribute as CFString, &raw) == .success,
          let raw = raw, CFGetTypeID(raw) == AXValueGetTypeID() else { return nil }
    var range = CFRange()
    guard AXValueGetValue(unsafeBitCast(raw, to: AXValue.self), .cfRange, &range),
          range.location >= 0, range.length == 0, range.location <= value.utf16.count else { return nil }
    return (value, range)
}

func setRange(_ field: AXUIElement, _ range: CFRange) -> Bool {
    var copy = range
    guard let value = AXValueCreate(.cfRange, &copy) else { return false }
    return AXUIElementSetAttributeValue(field, kAXSelectedTextRangeAttribute as CFString, value) == .success
}

func interactiveSafe(_ pending: Interactive, requireFocus: Bool) -> Bool {
    guard config.enabled, !IsSecureEventInputEnabled(), usesKeyboardLayout(),
          AXIsProcessTrusted(), CGPreflightListenEventAccess(), Date() < pending.deadline,
          let app = NSRunningApplication(processIdentifier: pending.pid), !app.isTerminated,
          !config.excluded_apps.contains(app.bundleIdentifier ?? "") else { return false }
    if requireFocus {
        guard NSWorkspace.shared.frontmostApplication?.processIdentifier == pending.pid else { return false }
        let axApp = AXUIElementCreateApplication(pending.pid)
        AXUIElementSetMessagingTimeout(axApp, 0.05)
        var current: CFTypeRef?
        guard AXUIElementCopyAttributeValue(axApp, kAXFocusedUIElementAttribute as CFString, &current) == .success,
              let current = current, CFGetTypeID(current) == AXUIElementGetTypeID(), CFEqual(current, pending.field) else { return false }
    }
    var role: CFTypeRef?; var subrole: CFTypeRef?
    let r = AXUIElementCopyAttributeValue(pending.field, kAXRoleAttribute as CFString, &role)
    let sr = AXUIElementCopyAttributeValue(pending.field, kAXSubroleAttribute as CFString, &subrole)
    return r == .success && (sr == .success || sr == .attributeUnsupported)
        && (subrole as? String) != kAXSecureTextFieldSubrole
        && [kAXTextFieldRole, kAXTextAreaRole, kAXComboBoxRole].contains(role as? String ?? "")
}

func interactiveDelimiter(_ delimiter: String, keyword: String, value: String, range: CFRange) -> String? {
    let content = Array(value.utf16)
    guard range.length == 0, range.location >= 0, range.location <= content.count else { return nil }
    // AppKit can store a Return event's CR as LF; preserve the field's actual newline.
    let candidates = [delimiter] + (delimiter == "\r" ? ["\n"] : delimiter == "\n" ? ["\r"] : [])
    for candidate in candidates {
        let suffix = Array((keyword + candidate).utf16)
        if range.location >= suffix.count,
           Array(content[(range.location - suffix.count)..<range.location]) == suffix { return candidate }
    }
    return nil
}

func beginInteractive(_ keyword: String, _ template: String, event: CGEvent) {
    guard let expansion = config.snippets.first(where: { $0.keyword == keyword && $0.text == template }),
          interactive == nil, let field = focused, !IsSecureEventInputEnabled(),
          let app = NSWorkspace.shared.frontmostApplication else { return }
    var length = 0; var units = [UniChar](repeating: 0, count: 4)
    event.keyboardGetUnicodeString(maxStringLength: units.count, actualStringLength: &length, unicodeString: &units)
    guard length > 0 && length <= units.count else { return }
    let delimiter = String(utf16CodeUnits: units, count: length)
    guard [" ", "\t", "\r", "\n"].contains(delimiter) else { return }
    let id = UUID().uuidString
    interactive = Interactive(id: id, pid: app.processIdentifier, field: field, keyword: keyword,
                              delimiter: delimiter, deadline: Date().addingTimeInterval(60))
    syncTimers()
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) {
        guard var pending = interactive, pending.id == id,
              interactiveSafe(pending, requireFocus: true), let (value, range) = axValue(field) else {
            if interactive?.id == id { cancelInteractive() }; return
        }
        guard let observed = interactiveDelimiter(delimiter, keyword: keyword, value: value, range: range) else { cancelInteractive(); return }
        pending.delimiter = observed
        pending.value = value; pending.range = range; interactive = pending
        emit(renderRequest(id, expansion: expansion))
    }
}

func receiveInteractive(_ object: [String: Any]) {
    guard let pending = interactive else { return }
    let id = pending.id
    let text: String
    let cursor: Int?
    switch parseReply(object, id: id) {
    case .ignore: return
    case .cancel: cancelInteractive(); return
    case .text(let value, let offset): text = value; cursor = offset
    }
    guard pending.value != nil, pending.range != nil, interactiveSafe(pending, requireFocus: false),
          let front = NSWorkspace.shared.frontmostApplication,
          front.processIdentifier == pending.pid || front.processIdentifier == getppid(),
          let app = NSRunningApplication(processIdentifier: pending.pid) else { cancelInteractive(); return }
    app.activate(options: [.activateIgnoringOtherApps])
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) {
        guard let current = interactive, current.id == id else { return }
        guard interactiveSafe(current, requireFocus: true),
              let (value, range) = axValue(current.field), let saved = current.value,
              value.utf16.elementsEqual(saved.utf16),
              let original = current.range, range.location == original.location, range.length == original.length,
              interactiveDelimiter(current.delimiter, keyword: current.keyword, value: value, range: range) == current.delimiter else { cancelInteractive(); return }
        var settable = DarwinBoolean(false)
        guard AXUIElementIsAttributeSettable(current.field, kAXSelectedTextAttribute as CFString, &settable) == .success,
              settable.boolValue else { cancelInteractive(); return }
        if cursor != nil {
            var rangeSettable = DarwinBoolean(false)
            guard AXUIElementIsAttributeSettable(current.field, kAXSelectedTextRangeAttribute as CFString, &rangeSettable) == .success,
                  rangeSettable.boolValue else { cancelInteractive(); return }
        }
        let count = (current.keyword + current.delimiter).utf16.count
        let start = original.location - count
        guard let expected = replacement(value, start: start, count: count, text: text, delimiter: current.delimiter),
              setRange(current.field, CFRange(location: start, length: count)) else { cancelInteractive(); return }
        guard AXUIElementSetAttributeValue(current.field, kAXSelectedTextAttribute as CFString, (text + current.delimiter) as CFString) == .success else {
            _ = setRange(current.field, original); cancelInteractive(); return
        }
        interactive = nil
        syncTimers()
        if let cursor = cursor {
            guard interactiveSafe(current, requireFocus: true), let (after, _) = axValue(current.field), after.utf16.elementsEqual(expected.utf16),
                  setRange(current.field, CFRange(location: start + cursor, length: 0)),
                  interactiveSafe(current, requireFocus: true), let (verified, selection) = axValue(current.field),
                  verified.utf16.elementsEqual(expected.utf16), selection.location == start + cursor, selection.length == 0 else {
                emit(["request_id": id, "completed": true, "status": "Text Expansion inserted, but cursor positioning could not be verified"])
                return
            }
        }
        emit(["request_id": id, "completed": true])
    }
}

func cancelInsertion() { insertion = nil; matcher.reset(); focusFailureSince = nil; syncTimers() }

// A busy editor can time out an AX query while consuming our Unicode events.
// Stop posting immediately, then resume only after validating the same field.
func focusUnavailable() {
    blocked = true
    if insertion == nil { matcher.reset(); focused = nil; return }
    if focusFailureSince == nil { focusFailureSince = Date() }
    // Large AppKit edits can block AX for over a second; keep input paused.
    if Date().timeIntervalSince(focusFailureSince!) >= 5 {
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
          !shouldSkipFocusQuery(frontmostPid: app.processIdentifier, parentPid: getppid(), selfPid: ProcessInfo.processInfo.processIdentifier),
          !config.excluded_apps.contains(app.bundleIdentifier ?? "") else {
        detachFocusObserver()
        resetFocusRetries()
        blocked = true; focused = nil; cancelInsertion(); return
    }
    let pid = app.processIdentifier
    if focusRetryPid != pid {
        resetFocusRetries(for: pid)
    }
    let observerAttached = ensureFocusObserver(for: pid)
    let axApp = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(axApp, 0.05)
    var value: CFTypeRef?
    let focusResult = AXUIElementCopyAttributeValue(axApp, kAXFocusedUIElementAttribute as CFString, &value)
    guard focusResult == .success,
          let value = value, CFGetTypeID(value) == AXUIElementGetTypeID() else {
        focusUnavailable()
        scheduleFocusRetryIfNeeded(for: pid)
        return
    }
    let field = unsafeBitCast(value, to: AXUIElement.self)
    if focused == nil || !CFEqual(focused!, field) { cancelInsertion(); focused = field }
    AXUIElementSetMessagingTimeout(field, 0.05)
    var role: CFTypeRef?; var subrole: CFTypeRef?
    let result = AXUIElementCopyAttributeValue(field, kAXRoleAttribute as CFString, &role)
    let subresult = AXUIElementCopyAttributeValue(field, kAXSubroleAttribute as CFString, &subrole)
    if result == .cannotComplete || subresult == .cannotComplete {
        focusUnavailable()
        scheduleFocusRetryIfNeeded(for: pid)
        return
    }
    focusFailureSince = nil
    if observerAttached {
        resetFocusRetries(for: pid)
    } else {
        scheduleFocusRetryIfNeeded(for: pid)
    }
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
    syncTimers()
}

func post(_ event: CGEvent) {
    event.setIntegerValueField(.eventSourceUserData, value: marker)
    event.post(tap: .cgSessionEventTap)
}

func expandMatch(_ match: (Int, String, String), event: CGEvent, proxy: CGEventTapProxy?, deferred: [CGEvent] = []) -> Bool {
    let (count, text, keyword) = match
    if needsRenderer(keyword, snippets: config.snippets) {
        beginInteractive(keyword, text, event: event)
        return false
    }
    replace(count, text, delimiter: event, proxy: proxy, deferred: deferred)
    return insertion != nil
}

func advanceInsertion() {
    guard !blocked, var pending = insertion else {
        if insertion == nil { syncTimers() }
        return
    }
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
        insertion = pending
        if next.type == .keyDown {
            // Replayed typing invalidates a pending exact-range request just like live typing.
            cancelInteractive()
            if let match = matchKey(next), expandMatch(match, event: next, proxy: nil, deferred: pending.deferred) {
                return
            }
        }
        post(next)
        return
    }
    insertion = nil
    syncTimers()
}

func matchKey(_ event: CGEvent) -> (Int, String, String)? {
    // Input methods compose text after the event tap; raw keys do not describe the field contents.
    guard usesKeyboardLayout() else { matcher.reset(); return nil }
    guard !event.flags.contains(.maskCommand), !event.flags.contains(.maskControl),
          !event.flags.contains(.maskAlternate), event.getIntegerValueField(.keyboardEventAutorepeat) == 0 else {
        matcher.reset(); return nil
    }
    if event.getIntegerValueField(.keyboardEventKeycode) == 51 { return matcher.accept("", backspace: true) }
    var length = 0; var units = [UniChar](repeating: 0, count: 64)
    event.keyboardGetUnicodeString(maxStringLength: units.count, actualStringLength: &length, unicodeString: &units)
    guard let (count, text, keyword) = matcher.accept(String(utf16CodeUnits: units, count: min(length, units.count))) else { return nil }
    return (count, text, keyword)
}

let callback: CGEventTapCallBack = { proxy, type, event, _ in
    if type == .tapDisabledByTimeout || type == .tapDisabledByUserInput {
        cancelInteractive(); cancelInsertion(); if let tap = tap { CGEvent.tapEnable(tap: tap, enable: true) }
        return Unmanaged.passUnretained(event)
    }
    if event.getIntegerValueField(.eventSourceUserData) == marker { return Unmanaged.passUnretained(event) }
    if IsSecureEventInputEnabled() { cancelInteractive(); cancelInsertion(); blocked = true; return Unmanaged.passUnretained(event) }
    if interactive != nil, NSWorkspace.shared.frontmostApplication?.processIdentifier != getppid(),
       type == .keyDown || (type != .keyDown && type != .keyUp) {
        cancelInteractive()
    }
    guard type == .keyDown || type == .keyUp else {
        cancelInsertion()
        scheduleCoalescedFocusRefresh()
        return Unmanaged.passUnretained(event)
    }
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
    let keyCode = event.getIntegerValueField(.keyboardEventKeycode)
    if config.enabled && (event.flags.contains(.maskCommand) || keyCode == 48 || keyCode == 53 || keyCode == 36) {
        scheduleCoalescedFocusRefresh()
    }
    guard interactive == nil, !blocked, config.enabled else {
        matcher.reset(); return Unmanaged.passUnretained(event)
    }
    if let match = matchKey(event), expandMatch(match, event: event, proxy: proxy) { return nil }
    return Unmanaged.passUnretained(event)
}

let args = CommandLine.arguments
if args.contains("--self-test") {
    assert(interactiveDelimiter("\r", keyword: ";hi", value: ";hi\n", range: CFRange(location: 4, length: 0)) == "\n")
    assert(interactiveDelimiter("\n", keyword: ";hi", value: ";hi\r", range: CFRange(location: 4, length: 0)) == "\r")
    assert(interactiveDelimiter(" ", keyword: ";hi", value: "😀;hi ", range: CFRange(location: 6, length: 0)) == " ")
    assert(interactiveDelimiter("\r", keyword: ";hi", value: ";hi ", range: CFRange(location: 4, length: 0)) == nil)
    assert(interactiveDelimiter("\t", keyword: ";hi", value: ";hi\n", range: CFRange(location: 4, length: 0)) == nil)
    assert(interactiveDelimiter("\r", keyword: ";hi", value: ";hi\n", range: CFRange(location: 4, length: 1)) == nil)
    assert(parseReply(["request_id": "other", "text": "x"], id: "id") == .ignore)
    assert(parseReply(["request_id": "id", "cancel": true], id: "id") == .cancel)
    assert(parseReply(["request_id": "id", "text": "😀"], id: "id") == .text("😀", nil))
    assert(parseReply(["request_id": "id", "text": String(repeating: "😀", count: 8193)], id: "id") == .cancel)
    assert(parseReply(["request_id":"id", "text":"a😀b", "cursor_utf16":0], id:"id") == .text("a😀b", 0))
    assert(parseReply(["request_id":"id", "text":"a😀b", "cursor_utf16":3], id:"id") == .text("a😀b", 3))
    assert(parseReply(["request_id":"id", "text":"a😀b", "cursor_utf16":4], id:"id") == .text("a😀b", 4))
    assert(parseReply(["request_id":"id", "text":"a😀b", "cursor_utf16":NSNull()], id:"id") == .text("a😀b", nil))
    for bad: Any in [true, 1.5, -1, 2, 5, "1"] {
        assert(parseReply(["request_id":"id", "text":"a😀b", "cursor_utf16":bad], id:"id") == .cancel)
    }
    assert(replacement("😀;hi suffix", start: 2, count: 4, text: "x😀", delimiter: " ") == "😀x😀 suffix")
    assert(replacement("x", start: -1, count: 1, text: "a", delimiter: " ") == nil)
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
    m.snippets["中文"] = "汉字"
    _ = m.accept("中"); _ = m.accept("文"); assert(m.accept(" ")?.1 == "汉字")
    m.snippets["éx"] = "composed"
    _ = m.accept("e"); _ = m.accept("\u{301}"); _ = m.accept("x")
    assert(m.accept(" ")?.1 == "composed")
    m.snippets["👩‍💻!"] = "joined"
    _ = m.accept("👩‍💻"); _ = m.accept("!")
    assert(m.accept(" ")?.1 == "joined")
    assert(requiresExactRange("éx") && requiresExactRange("👩‍💻!"))
    assert(!requiresExactRange(";hi"))
    assert(interactiveDelimiter(" ", keyword: "e\u{301}x", value: "e\u{301}x ", range: CFRange(location:4,length:0)) == " ")
    assert(interactiveDelimiter(" ", keyword: "e\u{301}x", value: "éx ", range: CFRange(location:3,length:0)) == nil)
    // Canonically equivalent strings can share an AX selection offset but have different UTF-16.
    let saved = ";hi éx"
    let changed = ";hi e\u{301}x"
    assert(saved == changed && !saved.utf16.elementsEqual(changed.utf16))
    assert(interactiveDelimiter(" ", keyword: ";hi", value: saved, range: CFRange(location: 4, length: 0)) == " ")
    assert(interactiveDelimiter(" ", keyword: ";hi", value: changed, range: CFRange(location: 4, length: 0)) == " ")
    let upper = Expansion(keyword: ";upper", text: "same", revision: "upper-plan", requires_render: true)
    let lower = Expansion(keyword: ";lower", text: "same", revision: "lower-plan", requires_render: true)
    let plain = Expansion(keyword: ";plain", text: "plain", revision: "plain-plan", requires_render: false)
    let modifiedClipboard = Expansion(keyword: ";clip", text: "{clipboard | uppercase}", revision: "clip-plan", requires_render: true)
    let modifiedDate = Expansion(keyword: ";date", text: "{date | uppercase}", revision: "date-plan", requires_render: true)
    let expansions = [upper, lower, plain, modifiedClipboard, modifiedDate]
    assert(needsRenderer(";upper", snippets: expansions) && needsRenderer(";lower", snippets: expansions))
    assert(needsRenderer(";clip", snippets: expansions) && needsRenderer(";date", snippets: expansions))
    assert(needsRenderer("missing", snippets: expansions) && !needsRenderer(";plain", snippets: expansions))
    let request = renderRequest("id", expansion: upper)
    assert(request["keyword"] as? String == ";upper" && request["revision"] as? String == "upper-plan")
    assert(renderRequest("id", expansion: lower)["revision"] as? String == "lower-plan")
    assert(request["template"] as? String == "same")
    config = Configuration(enabled: true, excluded_apps: [], snippets: expansions)
    let delimiter = CGEvent(keyboardEventSource: nil, virtualKey: 49, keyDown: true)!
    // No focused field or deletions: verify dispatch without observing or injecting input.
    insertion = Insertion(units: [66], deferred: [delimiter])
    assert(!expandMatch((0, "same", ";upper"), event: delimiter, proxy: nil))
    assert(insertion?.units == [66] && insertion?.deferred.count == 1)
    assert(expandMatch((0, "plain", ";plain"), event: delimiter, proxy: nil))
    assert(insertion?.units == Array("plain".utf16))
    insertion = Insertion(units: [65])
    matcher = Matcher(snippets: [";max": "fixture"])
    for c in ";ma" { _ = matcher.accept(String(c)) }
    focusUnavailable()
    assert(blocked && insertion != nil)
    advanceInsertion() // An unverified field must receive no injected events.
    assert(insertion?.offset == 0)
    _ = matcher.accept("x")
    assert(matcher.accept(" ")?.1 == "fixture") // Deferred token survives a transient AX failure.
    _ = matcher.accept(";")
    focusFailureSince = Date(timeIntervalSinceNow: -2)
    focusUnavailable()
    assert(blocked && insertion != nil && !matcher.token.isEmpty)
    focusFailureSince = Date(timeIntervalSinceNow: -6)
    focusUnavailable()
    assert(insertion == nil && focused == nil && matcher.token.isEmpty)
    assert(shouldSkipFocusQuery(frontmostPid: 0, parentPid: 100, selfPid: 200))
    assert(shouldSkipFocusQuery(frontmostPid: 100, parentPid: 100, selfPid: 200))
    assert(shouldSkipFocusQuery(frontmostPid: 200, parentPid: 100, selfPid: 200))
    assert(!shouldSkipFocusQuery(frontmostPid: 300, parentPid: 100, selfPid: 200))
    assert(!needsInsertionTimer(hasInsertion: false) && needsInsertionTimer(hasInsertion: true))
    assert(!needsFallbackTimer(hasInteractive: false, hasInsertion: false))
    assert(needsFallbackTimer(hasInteractive: true, hasInsertion: false))
    assert(needsFallbackTimer(hasInteractive: false, hasInsertion: true))
    assert(nextFocusRetryDelay(retryCount: 0) == 0.15)
    assert(nextFocusRetryDelay(retryCount: 1) == 0.30)
    assert(nextFocusRetryDelay(retryCount: 2) == 0.60)
    assert(nextFocusRetryDelay(retryCount: 3) == nil)
    assert(nextFocusRetryDelay(retryCount: -1) == nil)
    print("PASS: keyword, delimiters, boundary, backspace, overflow, reset, Unicode expansion, AX pause and deadline")
} else if args.contains("--permissions") {
    emit(permissions())
} else if args.contains("--request-permissions") {
    _ = AXIsProcessTrustedWithOptions([kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary)
    _ = CGRequestListenEventAccess()
    emit(permissions())
} else {
    daemonMode = true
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
        if let pending = interactive, let pid = NSWorkspace.shared.frontmostApplication?.processIdentifier,
           pid != pending.pid && pid != getppid() { cancelInteractive() }
        resetFocusRetries()
        blocked = true; focused = nil; cancelInsertion(); refreshFocus()
    }
    DistributedNotificationCenter.default().addObserver(forName: NSNotification.Name(kTISNotifySelectedKeyboardInputSourceChanged as String), object: nil, queue: .main) { _ in
        cancelInteractive(); cancelInsertion()
    }
    // A dedicated stdin reader keeps config parsing out of the event tap callback.
    DispatchQueue.global().async {
        while let line = readLine() {
            guard line.utf8.count <= 8 * 1_048_576, let data = line.data(using: .utf8) else { continue }
            if let object = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any], object["request_id"] != nil {
                DispatchQueue.main.async { receiveInteractive(object) }
                continue
            }
            guard let value = try? JSONDecoder().decode(Configuration.self, from: data), value.snippets.count <= 1000 else { continue }
            DispatchQueue.main.async {
                cancelInteractive()
                config = value
                matcher.snippets = Dictionary(value.snippets.map { ($0.keyword, $0.text) }, uniquingKeysWith: { _, new in new })
                cancelInsertion(); resetFocusRetries(); refreshFocus()
                emit(["status": value.enabled ? "Text Expansion active · local only" : "Text Expansion paused"])
            }
        }
        DispatchQueue.main.async { cancelInteractive(); exit(0) } // Never observe keys as an orphan.
    }
    emit(["ready": true])
    CFRunLoopRun()
}
