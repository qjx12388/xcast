// Original XCast artwork. Run with an output .iconset directory, then use iconutil.
import AppKit

guard CommandLine.arguments.count == 2 else { fatalError("Usage: generate-app-icon /tmp/XCast.iconset") }
let output = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
try FileManager.default.createDirectory(at: output, withIntermediateDirectories: true)
let sizes = [(16, 1), (16, 2), (32, 1), (32, 2), (128, 1), (128, 2), (256, 1), (256, 2), (512, 1), (512, 2)]
for (points, scale) in sizes {
    let pixels = points * scale
    let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: pixels, pixelsHigh: pixels,
                                  bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
                                  isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    let context = NSGraphicsContext(bitmapImageRep: bitmap)!
    NSGraphicsContext.current = context
    context.cgContext.scaleBy(x: CGFloat(pixels) / 1024, y: CGFloat(pixels) / 1024)
    let tile = NSBezierPath(roundedRect: NSRect(x: 100, y: 100, width: 824, height: 824), xRadius: 184, yRadius: 184)
    NSGraphicsContext.saveGraphicsState()
    let shadow = NSShadow()
    shadow.shadowColor = NSColor.black.withAlphaComponent(0.24)
    shadow.shadowOffset = NSSize(width: 0, height: -12)
    shadow.shadowBlurRadius = 24
    shadow.set()
    NSColor(srgbRed: 0.04, green: 0.09, blue: 0.13, alpha: 1).setFill()
    tile.fill()
    NSGraphicsContext.restoreGraphicsState()
    NSGradient(starting: NSColor(srgbRed: 0.09, green: 0.18, blue: 0.23, alpha: 1),
               ending: NSColor(srgbRed: 0.025, green: 0.065, blue: 0.10, alpha: 1))!.draw(in: tile, angle: -90)
    NSColor.white.withAlphaComponent(0.10).setStroke()
    tile.lineWidth = 3
    tile.stroke()
    let mark = NSBezierPath()
    mark.move(to: NSPoint(x: 326, y: 714))
    mark.line(to: NSPoint(x: 698, y: 310))
    mark.move(to: NSPoint(x: 326, y: 310))
    mark.line(to: NSPoint(x: 698, y: 714))
    mark.lineWidth = 108
    mark.lineCapStyle = .round
    NSColor(srgbRed: 0.42, green: 0.95, blue: 0.83, alpha: 1).setStroke()
    mark.stroke()
    NSGraphicsContext.restoreGraphicsState()
    let name = "icon_\(points)x\(points)\(scale == 2 ? "@2x" : "").png"
    let png = bitmap.representation(using: .png, properties: [:])!
    let decoded = NSBitmapImageRep(data: png)!
    assert(decoded.pixelsWide == pixels && decoded.pixelsHigh == pixels)
    try png.write(to: output.appendingPathComponent(name), options: .atomic)
}
