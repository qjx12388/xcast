// Deliver the macOS URL-open event to only the isolated acceptance process.
import AppKit
import Carbon
import Vision

if CommandLine.arguments.count == 2, CommandLine.arguments[1] == "--check" {
    let session = CGSessionCopyCurrentDictionary() as? [String: Any]
    guard session?["CGSSessionScreenIsLocked"] as? Bool != true else {
        fputs("Unlock the macOS session before window acceptance; locked windows can return stale screenshots.\n", stderr)
        exit(1)
    }
    guard AXIsProcessTrusted() else { fputs("Accessibility permission required\n", stderr); exit(1) }
    exit(0)
}

if CommandLine.arguments.count >= 3, CommandLine.arguments[1] == "--activate",
   let pid = Int32(CommandLine.arguments[2]), let app = NSRunningApplication(processIdentifier: pid) {
    app.unhide()
    app.activate(options: [])
    exit(0)
}
if (CommandLine.arguments.count == 3 && CommandLine.arguments[1] == "--read") ||
   (CommandLine.arguments.count == 4 && CommandLine.arguments[1] == "--read-region") {
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    if CommandLine.arguments[1] == "--read-region" {
        let coordinates = CommandLine.arguments[3].split(separator: ",").compactMap { Double($0) }
        guard coordinates.count == 4 else { exit(2) }
        request.regionOfInterest = CGRect(x: coordinates[0], y: coordinates[1], width: coordinates[2], height: coordinates[3])
    }
    do {
        try VNImageRequestHandler(url: URL(fileURLWithPath: CommandLine.arguments[2])).perform([request])
        print((request.results ?? []).compactMap { $0.topCandidates(1).first?.string }.joined(separator: "\n"))
    } catch { exit(1) }
    exit(0)
}

guard CommandLine.arguments.count == 3, let pid = Int32(CommandLine.arguments[1]) else { exit(2) }
let event = NSAppleEventDescriptor(
    eventClass: AEEventClass(kInternetEventClass), eventID: AEEventID(kAEGetURL),
    targetDescriptor: NSAppleEventDescriptor(processIdentifier: pid),
    returnID: AEReturnID(kAutoGenerateReturnID), transactionID: AETransactionID(kAnyTransactionID))
event.setParam(NSAppleEventDescriptor(string: CommandLine.arguments[2]), forKeyword: AEKeyword(keyDirectObject))
do { _ = try event.sendEvent(options: [.noReply], timeout: 10) }
catch { fputs("URL event delivery failed\n", stderr); exit(1) }
