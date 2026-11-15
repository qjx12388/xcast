/// Runtime observations from the installed Raycast calculator, not generated XCast expectations.
#[test]
fn measured_numeric_boundary_corpus() {
    let mut mismatches = Vec::new();
    let mut count = 0;
    for line in include_str!("../../../docs/evidence/2026-11-15-r4-fidelity/native.jsonl").lines() {
        let case: serde_json::Value = serde_json::from_str(line).unwrap();
        let expression = case["expression"].as_str().unwrap();
        let expected = case.pointer("/response/evaluation/description").and_then(serde_json::Value::as_str);
        let actual = xcast_core::calculator_entry(expression).map(|entry| entry.title);
        if actual.as_deref() != expected {
            mismatches.push(format!("{expression}: expected {expected:?}, got {actual:?}"));
        }
        count += 1;
    }
    assert!(mismatches.is_empty(), "{} of {count} native cases differ:\n{}", mismatches.len(), mismatches.join("\n"));
}
