import Foundation
let current = Locale.current
print("Foundation.current.identifier=\(current.identifier)")
print("Foundation.current.calendar=\(current.calendar.identifier)")
print("Foundation.current.timeZone=\(TimeZone.current.identifier)")
print("Foundation.current.hourCycle=\(String(describing: current.hourCycle))")
let iso = ISO8601DateFormatter()
let instant = iso.date(from: "2022-06-15T13:44:00Z")!
let styles: [(String, DateFormatter.Style)] = [("short", .short), ("medium", .medium), ("long", .long), ("full", .full)]
let ids = ["en-US", "fr-FR", "en-US-u-hc-h23", "en-US-u-ca-buddhist", "zz-ZZ", "en_US"]
for id in ids {
    let locale = Locale(identifier: id)
    print("locale=\(id) resolvedIdentifier=\(locale.identifier) calendar=\(locale.calendar.identifier) hourCycle=\(String(describing: locale.hourCycle))")
    for (label, style) in styles {
        let f = DateFormatter()
        f.locale = locale
        f.timeZone = TimeZone(secondsFromGMT: 0)!
        f.dateStyle = style
        f.timeStyle = .none
        let date = f.string(from: instant)
        f.dateStyle = .none
        f.timeStyle = style
        let time = f.string(from: instant)
        f.dateStyle = style
        f.timeStyle = style
        let datetime = f.string(from: instant)
        print("  \(label) date=\(date.debugDescription) time=\(time.debugDescription) datetime=\(datetime.debugDescription)")
    }
    let f = DateFormatter()
    f.locale = locale
    f.timeZone = TimeZone(secondsFromGMT: 0)!
    f.setLocalizedDateFormatFromTemplate("EEEE")
    print("  weekday=\(f.string(from: instant).debugDescription)")
}
print("Foundation.availableIdentifiers.count=\(Locale.availableIdentifiers.count)")
for id in ids { print("availableIdentifiers exact \(id)=\(Locale.availableIdentifiers.contains(id))") }
for (label, style) in styles {
    let f = DateFormatter()
    f.locale = .current
    f.timeZone = TimeZone(secondsFromGMT: 0)!
    f.dateStyle = style
    f.timeStyle = .none
    let date = f.string(from: instant)
    f.dateStyle = .none
    f.timeStyle = style
    let time = f.string(from: instant)
    print("current \(label) date=\(date.debugDescription) time=\(time.debugDescription)")
}
