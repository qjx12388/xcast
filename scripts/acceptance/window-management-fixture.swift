import AppKit

let app = NSApplication.shared
app.setActivationPolicy(.regular)
let window = NSWindow(contentRect: NSRect(x: 240, y: 220, width: 520, height: 260), styleMask: [.titled, .closable, .resizable], backing: .buffered, defer: false)
window.collectionBehavior = [.fullScreenPrimary]
window.title = "XCast Window Management Owned Fixture"
let content = NSView()
let label = NSTextField(labelWithString: "Window Management fixture")
label.font = .systemFont(ofSize: 28)
label.translatesAutoresizingMaskIntoConstraints = false
content.addSubview(label)
NSLayoutConstraint.activate([
    label.centerXAnchor.constraint(equalTo: content.centerXAnchor),
    label.centerYAnchor.constraint(equalTo: content.centerYAnchor),
])
window.contentView = content
window.makeKeyAndOrderFront(nil)
app.activate(ignoringOtherApps: true)
app.run()
