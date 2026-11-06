import AppKit

let app = NSApplication.shared
app.setActivationPolicy(.regular)
let window = NSWindow(contentRect: NSRect(x: 240, y: 220, width: 520, height: 260), styleMask: [.titled, .closable], backing: .buffered, defer: false)
window.title = "XCast Window Management Owned Fixture"
window.contentView = NSTextField(labelWithString: "Window Management fixture")
window.makeKeyAndOrderFront(nil)
app.activate(ignoringOtherApps: true)
app.run()
