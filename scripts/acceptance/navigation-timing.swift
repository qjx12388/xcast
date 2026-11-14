// Native regression: act immediately after AX exposes input/navigation changes.
import AppKit
import ApplicationServices
import Carbon
let pid=Int32(CommandLine.arguments[1])!
let app=AXUIElementCreateApplication(pid)
let mouse = !CommandLine.arguments.contains("--ax-back")
let rounds=Int(CommandLine.arguments.last!) ?? 100
func attr(_ node:AXUIElement,_ name:String)->CFTypeRef? {
 var value:CFTypeRef?;AXUIElementCopyAttributeValue(node,name as CFString,&value);return value
}
func nodes(_ root:AXUIElement,_ depth:Int=0)->[AXUIElement] {
 if depth>5{return []}
 return [root]+((attr(root,kAXChildrenAttribute) as? [AXUIElement] ?? []).flatMap{nodes($0,depth+1)})
}
func all()->[AXUIElement] { (attr(app,kAXWindowsAttribute) as? [AXUIElement] ?? []).flatMap{nodes($0)} }
func id(_ n:AXUIElement)->String {attr(n,kAXIdentifierAttribute) as? String ?? ""}
func label(_ n:AXUIElement)->String {attr(n,kAXDescriptionAttribute) as? String ?? ""}
func value(_ n:AXUIElement)->String {attr(n,kAXValueAttribute) as? String ?? ""}
func node(_ name:String)->AXUIElement? {all().first{id($0)==name || label($0)==name}}
func text(_ name:String)->String {node(name).map{value($0)} ?? "<absent>"}
func heading()->String {node("heading").map{label($0)} ?? "<absent>"}
func die(_ message:String)->Never {
 fputs("FAIL: \(message) heading=\(heading())\n",stderr)
 for n in all() where !id(n).isEmpty {fputs("\(id(n)) label=\(label(n)) value=\(value(n))\n",stderr)}
 exit(1)
}
func wait(_ name:String,timeout:TimeInterval=8,_ predicate:()->Bool) {
 let deadline=Date().addingTimeInterval(timeout)
 while Date()<deadline {if predicate(){return};RunLoop.current.run(until:Date().addingTimeInterval(0.002))}
 die(name)
}
func press(_ name:String) {
 guard let n=node(name) else {die("missing \(name)")}
 if AXUIElementPerformAction(n,kAXPressAction as CFString) != .success {die("press \(name)")}
}
func set(_ name:String,_ s:String) {
 guard let n=node(name) else {die("missing \(name)")}
 if AXUIElementSetAttributeValue(n,kAXValueAttribute as CFString,s as CFString) != .success {die("set \(name)")}
}
func back() {
 if !mouse {press("back");return}
 guard let n=node("back"),let p=attr(n,kAXPositionAttribute),let s=attr(n,kAXSizeAttribute) else {die("back frame")}
 var point=CGPoint.zero;var size=CGSize.zero
 AXValueGetValue(unsafeBitCast(p,to:AXValue.self),.cgPoint,&point)
 AXValueGetValue(unsafeBitCast(s,to:AXValue.self),.cgSize,&size)
 guard size.width>0 && size.height>0 else {die("back layout not ready")}
 point.x+=size.width/2;point.y+=size.height/2
 for type in [CGEventType.leftMouseDown,.leftMouseUp] {
  CGEvent(mouseEventSource:nil,mouseType:type,mouseCursorPosition:point,mouseButton:.left)?.post(tap:.cghidEventTap)
  if type == .leftMouseDown {usleep(80_000)}
 }
}
guard AXIsProcessTrusted(), !IsSecureEventInputEnabled() else {die("AX denied or secure input")}
wait("application registered"){NSRunningApplication(processIdentifier:pid) != nil}
let running = NSRunningApplication(processIdentifier:pid)!
running.activate(options:[])
wait("root"){node("settings") != nil}
if let flag=CommandLine.arguments.firstIndex(of:"--catalog-refresh") {
 set("input","R1 Catalog")
 wait("catalog fixture"){node("entry:r1:alpha") != nil && node("entry:r1:beta") != nil}
 let beta=node("entry:r1:beta")!
 guard AXUIElementPerformAction(beta,kAXPickAction as CFString) == .success else {die("select beta")}
 wait("beta selected"){node("entry:r1:beta").map{attr($0,kAXSelectedAttribute) as? Bool} == true}
 let update=Process()
 update.executableURL=URL(fileURLWithPath:"/usr/bin/sqlite3")
 update.arguments=[CommandLine.arguments[flag+1],"UPDATE entries SET title='R1 Catalog Zulu' WHERE id='r1:alpha';"]
 try update.run();update.waitUntilExit()
 guard update.terminationStatus == 0 else {die("reorder fixture")}
 wait("periodic catalog refresh",timeout:75){node("entry:r1:alpha").map{label($0)} == "R1 Catalog Zulu"}
 guard node("entry:r1:beta").map({attr($0,kAXSelectedAttribute) as? Bool}) == true else {die("catalog refresh changed selection")}
 set("input","R1 Catalog Zulu")
 wait("new query selects first result"){node("entry:r1:alpha").map{attr($0,kAXSelectedAttribute) as? Bool} == true}
 print("PASS: periodic catalog reorder preserves selection; new query selects first result")
 exit(0)
}
if CommandLine.arguments.contains("--hidden") {
 running.hide()
 wait("hidden"){running.isHidden}
}
press("settings");wait("hub"){node("Command Settings") != nil}
press("Command Settings");wait("commands"){heading()=="Command Settings"}
set("input","Calculator");wait("calculator"){node("item:0").map{label($0)}=="Calculator"}
press("item:0");wait("alias field"){node("field:0") != nil}
set("field:0","mathbox");wait("alias changed"){text("field:0")=="mathbox"}
press("submit");wait("saved"){heading()=="Command Settings"}
running.activate(options:[])
wait("active"){running.isActive && !running.isHidden}
for i in 1...rounds {
 set("input","Settings");wait("filter settings"){text("input")=="Settings" && node("item:1") != nil}
 press("item:1");wait("second preferences"){node("field:0") != nil}
 back();wait("restore second"){text("input")=="Settings" && node("item:1").map{attr($0,kAXSelectedAttribute) as? Bool}==true}
 set("input","mathbox");wait("filter mathbox"){node("item:0").map{label($0)}=="Calculator"}
 press("item:0");wait("saved alias form"){text("field:0")=="mathbox"}
 press("back");wait("restore first"){text("input")=="mathbox" && node("item:0").map{attr($0,kAXSelectedAttribute) as? Bool}==true}
 print("navigation round \(i)");fflush(stdout)
}
