import AppKit
import ApplicationServices
import Foundation

// One probe process measures fresh XCast processes without timing compiler or shell startup.
let args = CommandLine.arguments
guard args.count == 6, let samples = Int(args[3]), samples > 0 else {
    fatalError("usage: performance-ax BINARY SANDBOX_PROFILE SAMPLES QUERY1 QUERY2")
}
func unlocked() -> Bool {
    let session = CGSessionCopyCurrentDictionary() as? [String: Any]
    guard let session, session["kCGSSessionOnConsoleKey"] as? Bool == true,
          session["kCGSessionLoginDoneKey"] as? Bool == true else { return false }
    return session["CGSSessionScreenIsLocked"] as? Bool != true
}
guard AXIsProcessTrusted(), unlocked() else { fatalError("Accessibility unavailable or screen locked") }

func attribute(_ node: AXUIElement, _ key: String) -> CFTypeRef? {
    AXUIElementSetMessagingTimeout(node, 2)
    var value: CFTypeRef?
    guard AXUIElementCopyAttributeValue(node, key as CFString, &value) == .success else { return nil }
    return value
}
func boolAttribute(_ app: AXUIElement, _ key: String) -> Bool {
    (attribute(app, key) as? Bool) ?? false
}
func find(_ app: AXUIElement, _ value: String, idOnly: Bool = false) -> AXUIElement? {
    func walk(_ node: AXUIElement, _ depth: Int) -> AXUIElement? {
        guard depth < 30 else { return nil }
        let id = attribute(node, kAXIdentifierAttribute) as? String
        let title = attribute(node, kAXTitleAttribute) as? String
        let label = attribute(node, kAXDescriptionAttribute) as? String
        if id == value || (!idOnly && (title == value || label == value)) { return node }
        for child in attribute(node, kAXChildrenAttribute) as? [AXUIElement] ?? [] {
            if let result = walk(child, depth + 1) { return result }
        }
        return nil
    }
    for window in attribute(app, kAXWindowsAttribute) as? [AXUIElement] ?? [] {
        if let result = walk(window, 0) { return result }
    }
    return nil
}
func wait(_ process: Process, stage: String, seconds: TimeInterval = 30, _ ready: () -> Bool) throws {
    let deadline = ProcessInfo.processInfo.systemUptime + seconds
    repeat {
        guard unlocked() else { throw NSError(domain: "screen locked", code: 1) }
        guard process.isRunning else { throw NSError(domain: "launcher exited", code: 1) }
        if ready() { return }
        Thread.sleep(forTimeInterval: 0.01)
    } while ProcessInfo.processInfo.systemUptime < deadline
    throw NSError(domain: "AX observation timed out at \(stage)", code: 1)
}
func milliseconds(_ start: TimeInterval) -> Double {
    (ProcessInfo.processInfo.systemUptime - start) * 1000
}
func setInput(_ app: AXUIElement, _ text: String) throws {
    guard let input = find(app, "input", idOnly: true),
          AXUIElementSetAttributeValue(input, kAXValueAttribute as CFString, text as CFString) == .success else {
        throw NSError(domain: "cannot set launcher input", code: 1)
    }
}

func parseCpuMilliseconds(_ raw: String) -> Double? {
    let parts = raw.split(separator: ":")
    if parts.count == 2, let minutes = Double(parts[0]), let seconds = Double(parts[1]) {
        return (minutes * 60.0 + seconds) * 1000.0
    }
    if parts.count == 3, let hours = Double(parts[0]), let minutes = Double(parts[1]), let seconds = Double(parts[2]) {
        return (hours * 3600.0 + minutes * 60.0 + seconds) * 1000.0
    }
    return nil
}
func sampleProcessMetrics(_ pid: Int32) throws -> (rssKib: Int, cpuMs: Double) {
    let ps = Process()
    ps.executableURL = URL(fileURLWithPath: "/bin/ps")
    ps.arguments = ["-o", "rss=,cputime=", "-p", String(pid)]
    let out = Pipe()
    ps.standardOutput = out
    ps.standardError = FileHandle.nullDevice
    try ps.run()
    let data = out.fileHandleForReading.readDataToEndOfFile()
    ps.waitUntilExit()
    guard ps.terminationStatus == 0,
          let text = String(data: data, encoding: .utf8) else {
        throw NSError(domain: "ps failed for pid \(pid)", code: 1)
    }
    let fields = text.split(whereSeparator: \.isWhitespace).map(String.init)
    guard fields.count == 2,
          let rssKib = Int(fields[0]),
          let cpuMs = parseCpuMilliseconds(fields[1]) else {
        throw NSError(domain: "unexpected ps output: \(text)", code: 1)
    }
    return (rssKib, cpuMs)
}

var startup: [Double] = []
var search: [Double] = []
var warmActivation: [Double] = []
var rssKib: [Int] = []
var cpuMs: [Double] = []
do {
    for _ in 0..<samples {
        guard unlocked() else { throw NSError(domain: "screen locked", code: 1) }
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/bin/sandbox-exec")
        process.arguments = ["-p", args[2], args[1]]
        process.standardOutput = FileHandle.nullDevice
        process.standardError = FileHandle.nullDevice
        let start = ProcessInfo.processInfo.systemUptime
        try process.run()
        defer {
            if process.isRunning { process.terminate() }
            let end = ProcessInfo.processInfo.systemUptime + 5
            while process.isRunning && ProcessInfo.processInfo.systemUptime < end { Thread.sleep(forTimeInterval: 0.05) }
            if process.isRunning { kill(process.processIdentifier, SIGKILL) }
            process.waitUntilExit()
        }
        let app = AXUIElementCreateApplication(process.processIdentifier)
        try wait(process, stage: "startup") { find(app, "input", idOnly: true) != nil }
        startup.append(milliseconds(start))
        guard let running = NSRunningApplication(processIdentifier: process.processIdentifier) else {
            throw NSError(domain: "application is unavailable", code: 1)
        }
        running.activate()
        AXUIElementSetAttributeValue(app, kAXFrontmostAttribute as CFString, kCFBooleanTrue)
        try wait(process, stage: "focus") { boolAttribute(app, kAXFrontmostAttribute) }
        try setInput(app, "XCast benchmark unmatched neutral 9845372")
        try wait(process, stage: "clear results") { find(app, args[4]) == nil && find(app, args[5]) == nil }
        for query in args[4...5] {
            guard find(app, query) == nil else { throw NSError(domain: "result already present before query", code: 1) }
            let began = ProcessInfo.processInfo.systemUptime
            try setInput(app, query)
            try wait(process, stage: "search result") { find(app, query) != nil }
            search.append(milliseconds(began))
        }
        for _ in 0..<3 {
            AXUIElementSetAttributeValue(app, kAXHiddenAttribute as CFString, kCFBooleanTrue)
            try wait(process, stage: "warm hide", seconds: 5) {
                boolAttribute(app, kAXHiddenAttribute) && !boolAttribute(app, kAXFrontmostAttribute)
            }
            let began = ProcessInfo.processInfo.systemUptime
            AXUIElementSetAttributeValue(app, kAXHiddenAttribute as CFString, kCFBooleanFalse)
            running.unhide()
            AXUIElementSetAttributeValue(app, kAXFrontmostAttribute as CFString, kCFBooleanTrue)
            running.activate()
            try wait(process, stage: "warm activation", seconds: 10) {
                boolAttribute(app, kAXFrontmostAttribute)
                    && !boolAttribute(app, kAXHiddenAttribute)
                    && find(app, "input", idOnly: true) != nil
            }
            warmActivation.append(milliseconds(began))
        }
        let metrics = try sampleProcessMetrics(process.processIdentifier)
        rssKib.append(metrics.rssKib)
        cpuMs.append(metrics.cpuMs)
    }
    assert(startup.count == samples && search.count == samples * 2 && warmActivation.count == samples * 3 && rssKib.count == samples && cpuMs.count == samples)
    let result = try JSONSerialization.data(withJSONObject: [
        "startup_ms": startup,
        "search_ms": search,
        "warm_activation_ms": warmActivation,
        "rss_kib": rssKib,
        "cpu_ms": cpuMs,
    ])
    print(String(decoding: result, as: UTF8.self))
} catch {
    fputs("\(error)\n", stderr)
    exit(1)
}
