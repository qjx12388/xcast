import AppKit
import Foundation

final class PasteView: NSView {
    let destination: URL
    init(destination: URL) { self.destination = destination; super.init(frame: NSRect(x: 0, y: 0, width: 450, height: 180)) }
    required init?(coder: NSCoder) { fatalError("unsupported") }
    override var acceptsFirstResponder: Bool { true }
    @objc func paste(_ sender: Any?) {
        let board = NSPasteboard.general
        let before = board.changeCount
        let declaredTypes = (board.pasteboardItems ?? []).map { $0.types.map(\.rawValue) }
        var unavailableTypes: [[String]] = []
        let items: [[[String]]] = (board.pasteboardItems ?? []).map { item in
            var unavailable: [String] = []
            let captured = item.types.compactMap { type -> [String]? in
                guard let data = item.data(forType: type) else { unavailable.append(type.rawValue); return nil }
                return [type.rawValue, data.base64EncodedString()]
            }
            unavailableTypes.append(unavailable)
            return captured
        }
        let png = board.data(forType: .png)?.base64EncodedString()
        let urls = (board.pasteboardItems ?? []).compactMap { item in
            item.string(forType: .fileURL) ?? item.string(forType: NSPasteboard.PasteboardType("dev.xcast.file-url"))
        }
        let result: [String: Any] = ["png": png as Any? ?? NSNull(), "urls": urls,
                                     "count": before, "countAfter": board.changeCount, "items": items,
                                     "declaredTypes": declaredTypes, "unavailableTypes": unavailableTypes]
        if let data = try? JSONSerialization.data(withJSONObject: result) {
            try? data.write(to: destination, options: .atomic)
            try? FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: destination.path)
        }
    }
    override func draw(_ dirtyRect: NSRect) {
        NSColor.white.setFill(); dirtyRect.fill()
        "XCast clipboard acceptance target".draw(at: NSPoint(x: 30, y: 80), withAttributes: [.font: NSFont.systemFont(ofSize: 18)])
    }
}
let app = NSApplication.shared
app.setActivationPolicy(.regular)
// A standalone AppKit app has no default Edit menu. Install a Paste key
// equivalent so Command-V reaches the focused view through the responder chain.
let mainMenu = NSMenu()
let appMenu = NSMenuItem()
appMenu.submenu = NSMenu(title: "Clipboard Acceptance")
mainMenu.addItem(appMenu)
let edit = NSMenuItem()
let editMenu = NSMenu(title: "Edit")
editMenu.addItem(withTitle: "Paste", action: #selector(PasteView.paste(_:)), keyEquivalent: "v")
edit.submenu = editMenu
mainMenu.addItem(edit)
app.mainMenu = mainMenu
let window = NSWindow(contentRect: NSRect(x: 200, y: 200, width: 450, height: 180), styleMask: [.titled, .closable], backing: .buffered, defer: false)
let view = PasteView(destination: URL(fileURLWithPath: CommandLine.arguments[1]))
window.title = "XCast Clipboard Acceptance"
window.contentView = view
window.makeKeyAndOrderFront(nil)
window.makeFirstResponder(view)
app.activate(ignoringOtherApps: true)
app.run()
