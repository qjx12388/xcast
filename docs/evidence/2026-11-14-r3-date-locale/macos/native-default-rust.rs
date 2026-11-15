#[derive(Clone, Copy)]
enum DateKind { Date, Time, Day, DateTime }
#[path = "../../../../crates/xcast-core/src/date_defaults_macos.rs"]
mod date_defaults_macos;
fn main() {
    let instant = chrono::DateTime::parse_from_rfc3339("2022-06-15T01:44:00Z").unwrap().to_utc();
    for zone in [chrono_tz::UTC, chrono_tz::America::Los_Angeles] {
        for (label, kind) in [("date", DateKind::Date), ("time", DateKind::Time), ("day", DateKind::Day), ("datetime", DateKind::DateTime)] {
            println!("{} {}: {}", zone, label, date_defaults_macos::render(kind, instant, Some(zone)).unwrap());
        }
    }
}
