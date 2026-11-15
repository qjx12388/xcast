//! Postfix factorial observations from the installed Raycast calculator.
//! Keep the original JSON records intact, including their numeric sign bits.

#[test]
fn measured_factorial_corpus() {
    let corpora = [
        include_str!("../../../docs/evidence/2026-11-15-r4-engine-reference/corpus.jsonl"),
        include_str!("../../../docs/evidence/2026-11-15-r4-implicit-reference/native.jsonl"),
        include_str!("../../../docs/evidence/2026-11-15-r4-grammar-reference/native.jsonl"),
        include_str!("../../../docs/evidence/2026-11-15-r4-function-matrix-reference/native.jsonl"),
        include_str!("../../../docs/evidence/2026-11-15-r4-factorial-literals/native.jsonl"),
        include_str!("../../../docs/evidence/2026-11-15-r4-factorial-boundaries/native.jsonl"),
        include_str!("../../../docs/evidence/2026-11-15-r4-factorial-boundaries/gamma.jsonl"),
        include_str!("../../../docs/evidence/2026-11-15-r4-factorial-boundaries/format.jsonl"),
        include_str!("../../../docs/evidence/2026-11-15-r4-factorial-boundaries/format-arithmetic.jsonl"),
    ];
    let mut mismatches = Vec::new();
    let mut count = 0;
    for line in corpora.into_iter().flat_map(str::lines) {
        let case: serde_json::Value = serde_json::from_str(line).unwrap();
        let expression = case["expression"].as_str().unwrap();
        if !expression.contains('!') { continue; }
        let expected = case.pointer("/response/evaluation/description").and_then(serde_json::Value::as_str);
        let actual = xcast_core::calculator_entry(expression).map(|entry| entry.title);
        if actual.as_deref() != expected {
            mismatches.push(format!("{expression}: expected {expected:?}, got {actual:?}"));
        }
        count += 1;
    }
    assert_eq!(count, 342, "factorial reference corpus changed or was skipped");
    assert!(mismatches.is_empty(), "{} of {count} native cases differ:\n{}", mismatches.len(), mismatches.join("\n"));
}
