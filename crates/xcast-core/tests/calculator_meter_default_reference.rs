//! Standalone meter defaults and expression-routing boundaries from Raycast.
#[test]
fn measured_meter_routes() {
    let mut count = 0;
    let mut failures = Vec::new();
    for line in include_str!("../../../docs/evidence/2026-11-15-r4-meter-default/en-US.jsonl").lines() {
        let row: serde_json::Value = serde_json::from_str(line).unwrap();
        let input = row["expression"].as_str().unwrap();
        let expected = row["response"]["evaluation"]["description"].as_str().unwrap();
        for query in [input.to_owned(), format!("={input}")] {
            let actual = xcast_core::calculator_entry(&query);
            if actual.as_ref().map(|entry| entry.title.as_str()) != Some(expected) {
                failures.push(format!("{query}: expected {expected:?}, got {:?}", actual.map(|entry| entry.title)));
            }
        }
        count += 1;
    }
    assert_eq!(count, 35);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    let entry = xcast_core::calculator_entry("1 M").unwrap();
    assert_eq!(entry.target, "3 feet 3.3700787402 inches");
}
