//! Shared launcher/AI routing checked against captured dimensional observations.

#[test]
fn measured_dimensional_routes() {
    let fixtures = [
        include_str!("../../../docs/evidence/2026-11-15-r4-specialized-dimensional-slice/native.jsonl"),
        include_str!("../../../docs/evidence/2026-11-15-r4-specialized-dimensional-slice/extra-native.jsonl"),
        include_str!("../../../docs/evidence/2026-11-15-r4-specialized-dimensional-slice/ordinary-native.jsonl"),
        include_str!("../../../docs/evidence/2026-11-15-r4-rates-slice/native.jsonl"),
    ];
    let mut count = 0;
    let mut differences = Vec::new();
    for line in fixtures.iter().flat_map(|fixture| fixture.lines()) {
        let row: serde_json::Value = serde_json::from_str(line).unwrap();
        let expression = row["expression"].as_str().unwrap();
        let expected = row["response"]["evaluation"]["description"].as_str()
            .filter(|description| !description.starts_with("Error:"));
        for query in [expression.to_owned(), format!("={expression}")] {
            let actual = xcast_core::calculator_entry(&query).map(|entry| entry.title);
            if actual.as_deref() != expected {
                differences.push(format!("{query}: expected {expected:?}, got {actual:?}"));
            }
        }
        count += 1;
    }
    assert_eq!(count, 106);
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}
