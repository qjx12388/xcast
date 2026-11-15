/// Runtime observations from the installed Raycast calculator, not generated XCast expectations.
#[test]
fn measured_numeric_boundary_corpus() {
    assert_native_cases(false, include_str!("../../../docs/evidence/2026-11-15-r4-fidelity/native.jsonl"));
}

#[test]
fn measured_expanded_function_corpus() {
    assert_native_cases(false, include_str!("../../../docs/evidence/2026-11-15-r4-functions-expanded/native.jsonl"));
}

#[test]
fn measured_comma_grammar_corpus() {
    assert_native_cases(true, include_str!("../../../docs/evidence/2026-11-15-r4-commas/native.jsonl"));
}

fn assert_native_cases(explicit: bool, corpus: &str) {
    let mut mismatches = Vec::new();
    let mut count = 0;
    for line in corpus.lines() {
        let case: serde_json::Value = serde_json::from_str(line).unwrap();
        let expression = case["expression"].as_str().unwrap();
        let expected = case.pointer("/response/evaluation/description").and_then(serde_json::Value::as_str);
        let query = if explicit { format!("= {expression}") } else { expression.to_owned() };
        let actual = xcast_core::calculator_entry(&query).map(|entry| entry.title);
        if actual.as_deref() != expected {
            mismatches.push(format!("{expression}: expected {expected:?}, got {actual:?}"));
        }
        count += 1;
    }
    assert!(mismatches.is_empty(), "{} of {count} native cases differ:\n{}", mismatches.len(), mismatches.join("\n"));
}
