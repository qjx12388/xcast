import Cocoa
import ApplicationServices
func observe(_ name: String, _ location: CGEventTapLocation) -> CFMachPort? {
    let label = Unmanaged.passRetained(name as NSString).toOpaque()
    return CGEvent.tapCreate(tap: location, place: .tailAppendEventTap, options: .listenOnly,
        eventsOfInterest: CGEventMask(1 << CGEventType.scrollWheel.rawValue),
        callback: { _, type, event, context in
            let label = Unmanaged<NSString>.fromOpaque(context!).takeUnretainedValue()
            print("\(label) time=\(event.timestamp) target=\(event.getIntegerValueField(.eventTargetUnixProcessID)) source=\(event.getIntegerValueField(.eventSourceUnixProcessID)) x=\(event.location.x) y=\(event.location.y) delta=\(event.getIntegerValueField(.scrollWheelEventPointDeltaAxis1))")
            fflush(stdout)
            return Unmanaged.passUnretained(event)
        }, userInfo: label)
}
var taps: [CFMachPort] = []
for (label, position) in [("HID", CGEventTapLocation.cghidEventTap), ("ANNOTATED", CGEventTapLocation.cgAnnotatedSessionEventTap)] {
    guard let port = observe(label, position) else { print("UNAVAILABLE \(label)"); exit(1) }
    taps.append(port)
    CFRunLoopAddSource(CFRunLoopGetMain(), CFMachPortCreateRunLoopSource(kCFAllocatorDefault, port, 0), .commonModes)
    CGEvent.tapEnable(tap: port, enable: true)
}
print("READY"); fflush(stdout)
CFRunLoopRun()
