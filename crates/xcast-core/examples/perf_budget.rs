//! Deterministic R1 release-budget benchmark for `xcast-core` indexing and search.
use serde_json::json;
use std::collections::HashMap;
use std::time::Instant;
use xcast_core::{calculator_entry, Entry, EntryKind, LauncherPreference, LauncherUsage, SearchIndex};

const INDEX_P95_BUDGET_MS: f64 = 100.0;
const SEARCH_P95_BUDGET_MS: f64 = 45.0;

const KINDS: [EntryKind; 9] = [
    EntryKind::Application,
    EntryKind::File,
    EntryKind::Quicklink,
    EntryKind::Snippet,
    EntryKind::Note,
    EntryKind::Command,
    EntryKind::Extension,
    EntryKind::Calculator,
    EntryKind::ScriptCommand,
];

const WORDS: [&str; 6] = [
    "Orchard",
    "Telescope",
    "Harbor",
    "Notebook",
    "Satellite",
    "Calendar",
];

const CJK_TITLES: [&str; 4] = ["微信文档", "日历日程", "快速笔记", "系统设置"];

const QUERIES: [&str; 8] = [
    "Orchard project 00000",
    "Telesc",
    "Harbor draft",
    "weixin",
    "wx",
    "Satelite",
    "definitely-unmatched-query-99999",
    "= 128 km to mi",
];

fn build_fixture(count: usize) -> (Vec<Entry>, HashMap<String, LauncherUsage>, HashMap<String, LauncherPreference>) {
    let mut entries = Vec::with_capacity(count);
    let mut usage = HashMap::new();
    let mut preferences = HashMap::new();
    for i in 0..count {
        let group = i / 4;
        let variant = i % 4;
        let mut title = if i % 10 == 0 {
            format!("{} {:05}", CJK_TITLES[group % CJK_TITLES.len()], group)
        } else {
            format!("{} project {:05}", WORDS[group % WORDS.len()], group)
        };
        title.push_str(["", " draft", " drafts", " archive"][variant]);
        for _ in 0..(group % 5) {
            title.push_str(" reference material");
        }
        let id = format!("varied:{i:08}");
        if i % 20 == 0 {
            usage.insert(
                id.clone(),
                LauncherUsage {
                    favorite: i % 40 == 0,
                    launches: (i % 17) as i64,
                    last_used: 1_700_000_000 + i as i64,
                },
            );
        }
        if i % 25 == 0 {
            preferences.insert(
                id.clone(),
                LauncherPreference {
                    alias: format!("a{i}"),
                    hotkey: String::new(),
                    ..Default::default()
                },
            );
        }
        entries.push(Entry {
            id,
            kind: KINDS[i % KINDS.len()],
            title,
            subtitle: format!("Synthetic {} record", WORDS[(group + 1) % WORDS.len()]),
            target: format!("/fixture/{i:08}"),
        });
    }
    (entries, usage, preferences)
}

fn summary(values: &[f64]) -> serde_json::Value {
    let mut ordered = values.to_vec();
    ordered.sort_by(f64::total_cmp);
    let len = ordered.len();
    let median = if len % 2 == 1 {
        ordered[len / 2]
    } else {
        (ordered[len / 2 - 1] + ordered[len / 2]) / 2.0
    };
    let p95_idx = (len * 95).div_ceil(100).saturating_sub(1);
    json!({
        "min": ordered[0],
        "median": median,
        "p95": ordered[p95_idx],
        "max": ordered[len - 1],
    })
}

fn linux_vmhwm_kib() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = text.lines().find(|line| line.starts_with("VmHWM:"))?;
    line.split_whitespace().nth(1)?.parse::<u64>().ok()
}

fn parse_arg(args: &[String], flag: &str, default: usize) -> usize {
    args.windows(2)
        .find(|pair| pair[0] == flag)
        .and_then(|pair| pair[1].parse::<usize>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(default)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let entries_count = parse_arg(&args, "--entries", 10_000);
    let rounds = parse_arg(&args, "--rounds", 50);
    let index_rounds = parse_arg(&args, "--index-rounds", 5);
    let check_budget = args.iter().any(|arg| arg == "--check-budget");

    let (entries, usage, preferences) = build_fixture(entries_count);

    let mut index_ms = Vec::with_capacity(index_rounds);
    let mut active_index = SearchIndex::default();
    for _ in 0..index_rounds {
        let mut index = SearchIndex::default();
        let batch = entries.clone();
        let start = Instant::now();
        index.update(batch);
        index_ms.push(start.elapsed().as_secs_f64() * 1000.0);
        active_index = index;
    }

    // Warm one search outside timing, then measure all query classes.
    let _ = active_index.search("Orchard", 100, &usage, &preferences);
    let mut search_ms = Vec::with_capacity(rounds * QUERIES.len());
    let mut per_query_ms = vec![Vec::with_capacity(rounds); QUERIES.len()];
    for _ in 0..rounds {
        for (query_index, query) in QUERIES.iter().enumerate() {
            let start = Instant::now();
            let results = active_index.search(query, 100, &usage, &preferences);
            let calc = calculator_entry(query);
            std::hint::black_box((results.len(), calc));
            let elapsed = start.elapsed().as_secs_f64() * 1000.0;
            search_ms.push(elapsed);
            per_query_ms[query_index].push(elapsed);
        }
    }

    let index_summary = summary(&index_ms);
    let search_summary = summary(&search_ms);
    let per_query_p95: serde_json::Map<String, serde_json::Value> = QUERIES
        .iter()
        .enumerate()
        .map(|(index, query)| ((*query).to_owned(), summary(&per_query_ms[index])["p95"].clone()))
        .collect();
    let index_p95 = index_summary["p95"].as_f64().unwrap_or(f64::INFINITY);
    let search_p95 = search_summary["p95"].as_f64().unwrap_or(f64::INFINITY);
    let passed = index_p95 <= INDEX_P95_BUDGET_MS && search_p95 <= SEARCH_P95_BUDGET_MS;

    let report = json!({
        "entries": entries_count,
        "index_rounds": index_rounds,
        "rounds": rounds,
        "queries_per_round": QUERIES.len(),
        "index_build_ms": index_summary,
        "search_ms": search_summary,
        "per_query_p95_ms": per_query_p95,
        "max_rss_kib": linux_vmhwm_kib(),
        "budget": {
            "index_p95_limit_ms": INDEX_P95_BUDGET_MS,
            "search_p95_limit_ms": SEARCH_P95_BUDGET_MS,
        },
        "passed": passed,
    });
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
    if check_budget && !passed {
        std::process::exit(1);
    }
}
