// Validate only XCast's system file icon and the specified running application's icon.
import AppKit

guard CommandLine.arguments.count == 4, let pid = Int32(CommandLine.arguments[2]) else {
    fatalError("Usage: application-brand APP_PATH PID OUTPUT_DIRECTORY")
}
let app = URL(fileURLWithPath: CommandLine.arguments[1])
let output = URL(fileURLWithPath: CommandLine.arguments[3], isDirectory: true)
guard let running = NSRunningApplication(processIdentifier: pid),
      running.bundleURL?.standardizedFileURL == app.standardizedFileURL,
      let runningIcon = running.icon else { fatalError("Expected running XCast bundle") }
for (name, icon) in [("system-file-icon", NSWorkspace.shared.icon(forFile: app.path)), ("running-app-icon", runningIcon)] {
    let canvas = NSImage(size: NSSize(width: 128, height: 128))
    canvas.lockFocus()
    icon.draw(in: NSRect(x: 0, y: 0, width: 128, height: 128), from: .zero, operation: .copy, fraction: 1)
    canvas.unlockFocus()
    let bitmap = NSBitmapImageRep(data: canvas.tiffRepresentation!)!
    let color = bitmap.colorAt(x: bitmap.pixelsWide / 2, y: bitmap.pixelsHigh / 2)!.usingColorSpace(.sRGB)!
    precondition(color.redComponent < 0.65 && color.greenComponent > 0.7 && color.blueComponent > 0.5 && color.alphaComponent > 0.9,
                 "\(name) does not show the teal XCast mark: \(color)")
    try bitmap.representation(using: .png, properties: [:])!.write(to: output.appendingPathComponent(name + ".png"), options: .atomic)
    print("PASS \(name): teal mark visible")
}
