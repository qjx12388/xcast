import AppKit
import ApplicationServices
let app=AXUIElementCreateApplication(pid_t(CommandLine.arguments[1])!)
func attr(_ n:AXUIElement,_ k:String)->CFTypeRef?{var x:CFTypeRef?;AXUIElementCopyAttributeValue(n,k as CFString,&x);return x}
func walk(_ n:AXUIElement,_ d:Int,_ mode:String){if d>30{return};let role=attr(n,"AXRole") as? String ?? "";let title=attr(n,"AXTitle") as? String ?? "";let desc=attr(n,"AXDescription") as? String ?? "";if mode == "set" && role == "AXTextField" && title == "Search for apps or commands…" {print("set",AXUIElementSetAttributeValue(n,kAXValueAttribute as CFString,CommandLine.arguments[2] as CFString).rawValue)}; if mode == "read" && ["AXStaticText","AXRow","AXTextField"].contains(role){let v=attr(n,"AXValue") as? String ?? ""; print("\(d)|\(role)|\(title)|\(desc)|\(v)")};for c in (attr(n,"AXChildren") as? [AXUIElement] ?? []){walk(c,d+1,mode)}}
for w in (attr(app,"AXWindows") as? [AXUIElement] ?? []){walk(w,0,"set")}
Thread.sleep(forTimeInterval:0.8)
for w in (attr(app,"AXWindows") as? [AXUIElement] ?? []){walk(w,0,"read")}
