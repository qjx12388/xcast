import AppKit
import Foundation
let privateType = NSPasteboard.PasteboardType("dev.xcast.file-url")
final class NativeFile: NSObject, NSPasteboardWriting {
 let url: NSURL
 init(_ url: URL) { self.url = url as NSURL }
 func writableTypes(for pasteboard: NSPasteboard) -> [NSPasteboard.PasteboardType] { [.fileURL, privateType] }
 func pasteboardPropertyList(forType type: NSPasteboard.PasteboardType) -> Any? {
  type == privateType ? url.absoluteString : url.pasteboardPropertyList(forType: type)
 }
 func writingOptions(forType type: NSPasteboard.PasteboardType, pasteboard: NSPasteboard) -> NSPasteboard.WritingOptions {
  type == privateType ? [] : url.writingOptions(forType: type, pasteboard: pasteboard)
 }
}
let a = CommandLine.arguments
let mode = a[1], expected = Int(a[2])!, marker = a[3], name = a[4]
let board = name == "general" ? NSPasteboard.general : NSPasteboard(name: NSPasteboard.Name(name))
let urls = a.dropFirst(5).map { URL(fileURLWithPath: $0) }
var items: [NSPasteboardWriting] = []
for (index, url) in urls.enumerated() {
 if mode == "direct" {
  items.append(url as NSURL)
  let identity = NSPasteboardItem()
  precondition(identity.setString(marker + ":" + String(index), forType: NSPasteboard.PasteboardType("dev.xcast.acceptance-marker")))
  items.append(identity)
  continue
 }
 if mode == "native" { items.append(NativeFile(url)); continue }
 let item = NSPasteboardItem()
 let value = url.absoluteString
 if mode == "string" { precondition(item.setString(value, forType: .fileURL)) }
 else if mode == "data" { precondition(item.setData(Data(value.utf8), forType: .fileURL)) }
 else { fatalError("invalid mode") }
 precondition(item.setString(value, forType: NSPasteboard.PasteboardType("dev.xcast.file-url")))
 items.append(item)
}
let sentinel = NSPasteboardItem()
precondition(sentinel.setString(marker, forType: NSPasteboard.PasteboardType("dev.xcast.acceptance-marker")))
items.append(sentinel)
guard board.changeCount == expected else { fputs("intervening clipboard change\n", stderr); exit(1) }
board.clearContents()
guard board.changeCount == expected + 1 else { fputs("intervening change after clear\n", stderr); exit(1) }
guard board.writeObjects(items) else { fputs("clipboard write failed\n", stderr); exit(1) }
guard board.changeCount == expected + 1 else { fputs("intervening change during write\n", stderr); exit(1) }
print(board.changeCount)
