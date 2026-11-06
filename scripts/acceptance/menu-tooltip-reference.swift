// Minimal AppKit reference for MenuBarExtra alternate-item tooltip behavior.
// This fixture is intentionally not launched by automation: compile it and
// run it manually only when a native comparison is needed.

import AppKit

final class ReferenceDelegate: NSObject, NSApplicationDelegate {
    private var statusItem: NSStatusItem!

    private func templateIcon() -> NSImage {
        let image = NSImage(size: NSSize(width: 18, height: 18))
        image.lockFocus()
        NSColor.black.setFill()
        NSBezierPath(ovalIn: NSRect(x: 2, y: 2, width: 14, height: 14)).fill()
        image.unlockFocus()
        image.isTemplate = true
        return image
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        statusItem.button?.title = "Reference"
        statusItem.button?.toolTip = "Reference status tooltip"
        let icon = templateIcon()
        statusItem.button?.image = icon

        let menu = NSMenu()
        let primary = NSMenuItem(
            title: "Primary",
            action: #selector(activatePrimary(_:)),
            keyEquivalent: ""
        )
        primary.target = self
        primary.toolTip = "Primary tooltip"
        primary.image = icon

        let alternate = NSMenuItem(
            title: "Alternate",
            action: #selector(activateAlternate(_:)),
            keyEquivalent: ""
        )
        alternate.target = self
        alternate.keyEquivalentModifierMask = [.option]
        alternate.isAlternate = true
        alternate.toolTip = "Alternate tooltip"
        alternate.image = icon

        // Keep the same adjacency and ordering used by the XCast native menu
        // bridge: primary followed immediately by its alternate.
        menu.addItem(primary)
        menu.addItem(alternate)
        menu.addItem(.separator())
        menu.addItem(withTitle: "Status", action: nil, keyEquivalent: "")
        statusItem.menu = menu
    }

    @objc private func activatePrimary(_ sender: NSMenuItem) {
        NSLog("reference primary action")
    }

    @objc private func activateAlternate(_ sender: NSMenuItem) {
        NSLog("reference alternate action")
    }
}

let application = NSApplication.shared
let delegate = ReferenceDelegate()
application.delegate = delegate
application.setActivationPolicy(.accessory)
application.run()
