// Owned URL receiver for macOS Quicklink acceptance; does not load the URL.
import AppKit
import Carbon

class Receiver: NSObject, NSApplicationDelegate {
    func applicationWillFinishLaunching(_ notification: Notification) {
        NSAppleEventManager.shared().setEventHandler(self, andSelector: #selector(receive(_:reply:)),
            forEventClass: AEEventClass(kInternetEventClass), andEventID: AEEventID(kAEGetURL))
    }
    @objc func receive(_ event: NSAppleEventDescriptor, reply: NSAppleEventDescriptor) {
        guard let value = event.paramDescriptor(forKeyword: keyDirectObject)?.stringValue,
              let path = Bundle.main.object(forInfoDictionaryKey: "XCastCapturePath") as? String else { return }
        guard let data = (value + "\n").data(using: .utf8) else { return }
        if !FileManager.default.fileExists(atPath: path) { FileManager.default.createFile(atPath: path, contents: nil) }
        guard let file = FileHandle(forWritingAtPath: path) else { return }
        file.seekToEndOfFile()
        file.write(data)
        file.closeFile()
    }
}
let app = NSApplication.shared
let delegate = Receiver()
app.delegate = delegate
app.setActivationPolicy(.accessory)
app.run()
