//! Comparison with captured native engine results. Four engine-only cases are
//! excluded because their launcher claiming and unit preferences are unmeasured.

#[test]
fn measured_implicit_engine_corpus() {
    let corpus = include_str!("../../../docs/evidence/2026-11-15-r4-implicit-reference/native.jsonl");
    let mut differences = Vec::new();
    let mut count = 0;
    for line in corpus.lines() {
        let row: serde_json::Value = serde_json::from_str(line).unwrap();
        let expression = row["expression"].as_str().unwrap();
        if matches!(expression, "2 3" | "2.0 3" | "2m" | "2 m") { continue; }
        let expected = row["response"]["evaluation"]["description"].as_str();
        let actual = xcast_core::calculator_entry(expression).map(|entry| entry.title);
        if actual.as_deref() != expected {
            differences.push(format!("{expression}: expected {expected:?}, got {actual:?}"));
        }
        count += 1;
    }
    assert_eq!(count, 100);
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

#[test]
fn measured_percent_spacing_and_parentheses() {
    let corpus = include_str!("../../../docs/evidence/2026-11-15-r4-implicit-reference/percent-context-native.jsonl");
    let mut differences = Vec::new();
    for line in corpus.lines() {
        let row: serde_json::Value = serde_json::from_str(line).unwrap();
        let expression = row["expression"].as_str().unwrap();
        let expected = row["response"]["evaluation"]["description"].as_str();
        let actual = xcast_core::calculator_entry(expression).map(|entry| entry.title);
        if actual.as_deref() != expected {
            differences.push(format!("{expression}: expected {expected:?}, got {actual:?}"));
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

#[test]
fn measured_cross_feature_expressions() {
    let corpus = include_str!("../../../docs/evidence/2026-11-15-r4-implicit-reference/cross-feature-native.jsonl");
    let mut differences = Vec::new();
    for line in corpus.lines() {
        let row: serde_json::Value = serde_json::from_str(line).unwrap();
        let expression = row["expression"].as_str().unwrap();
        let expected = row["response"]["evaluation"]["description"].as_str();
        let actual = xcast_core::calculator_entry(expression).map(|entry| entry.title);
        if actual.as_deref() != expected {
            differences.push(format!("{expression}: expected {expected:?}, got {actual:?}"));
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}
