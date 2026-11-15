import Foundation
let instant = ISO8601DateFormatter().date(from: "2022-06-15T01:44:00Z")!
for zone in ["UTC", "America/Los_Angeles"] {
    for kind in ["date", "time", "day", "datetime"] {
        let formatter = DateFormatter()
        formatter.locale = .current
        formatter.timeZone = TimeZone(identifier: zone)!
        switch kind {
        case "date": formatter.dateStyle = .medium
        case "time": formatter.timeStyle = .short
        case "day": formatter.dateFormat = "EEEE"
        default:
            formatter.dateStyle = .medium
            formatter.timeStyle = .short
        }
        print("\(zone) \(kind): \(formatter.string(from: instant))")
    }
}
