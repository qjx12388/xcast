use crate::{Entry, EntryKind, LauncherPreference, LauncherUsage};
use pinyin::ToPinyin;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use unicode_normalization::UnicodeNormalization;

fn normalized(value: &str) -> String {
    if value.is_ascii() {
        value.to_ascii_lowercase()
    } else {
        value.nfkc().flat_map(char::to_lowercase).collect()
    }
}

#[inline]
fn is_already_normalized_ascii(value: &str) -> bool {
    value.is_ascii() && !value.bytes().any(|b| b.is_ascii_uppercase())
}

#[inline]
fn char_bit(ch: char) -> u64 {
    let idx = match ch {
        'a'..='z' => (ch as u32) - ('a' as u32),
        '0'..='9' => 26 + ((ch as u32) - ('0' as u32)),
        _ => 36 + ((ch as u32) % 28),
    };
    1u64 << idx
}

#[inline]
fn char_mask(value: &str) -> u64 {
    let mut mask = 0u64;
    if value.is_ascii() {
        for &b in value.as_bytes() {
            if !b.is_ascii_whitespace() {
                mask |= char_bit(b as char);
            }
        }
    } else {
        for ch in value.chars() {
            if !ch.is_whitespace() {
                mask |= char_bit(ch);
            }
        }
    }
    mask
}

fn edit_dist_le_1<T: Eq>(a: &[T], b: &[T]) -> bool {
    let al = a.len();
    let bl = b.len();
    if al.abs_diff(bl) > 1 {
        return false;
    }
    let min_len = al.min(bl);
    let mut i = 0;
    while i < min_len && a[i] == b[i] {
        i += 1;
    }
    if i == min_len {
        return true;
    }
    if al == bl {
        a[i + 1..] == b[i + 1..]
            || (i + 1 < al
                && a[i] == b[i + 1]
                && a[i + 1] == b[i]
                && a[i + 2..] == b[i + 2..])
    } else if al > bl {
        a[i + 1..] == b[i..]
    } else {
        a[i..] == b[i + 1..]
    }
}

fn osa_le_2_stripped<T: Eq>(a: &[T], b: &[T]) -> bool {
    let al = a.len();
    let bl = b.len();
    if al == 0 {
        return bl <= 2;
    }
    if bl == 0 {
        return al <= 2;
    }
    if al.abs_diff(bl) > 2 {
        return false;
    }
    // Inputs are bounded by `word.len() <= 128` and `|len(a) - len(b)| <= 2`.
    let mut prev2 = [3u8; 132];
    let mut prev1 = [3u8; 132];
    let mut curr = [3u8; 132];
    for (j, slot) in prev1.iter_mut().enumerate().take(bl.min(2) + 1) {
        *slot = j as u8;
    }
    for i in 1..=al {
        curr[0] = (i as u8).min(3);
        let j_lo = i.saturating_sub(2).max(1);
        let j_hi = (i + 2).min(bl);
        if j_lo > 1 {
            curr[j_lo - 1] = 3;
        }
        if j_hi < bl {
            curr[j_hi + 1] = 3;
        }
        let mut row_min = curr[0];
        for j in j_lo..=j_hi {
            let cost = u8::from(a[i - 1] != b[j - 1]);
            let mut d = (prev1[j] + 1)
                .min(curr[j - 1] + 1)
                .min(prev1[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d = d.min(prev2[j - 2] + 1);
            }
            let clamped = d.min(3);
            curr[j] = clamped;
            if clamped < row_min {
                row_min = clamped;
            }
        }
        if row_min > 2 {
            return false;
        }
        std::mem::swap(&mut prev2, &mut prev1);
        std::mem::swap(&mut prev1, &mut curr);
    }
    prev1[bl] <= 2
}

#[inline]
fn ascii_freq_dist_gt_2(a: &[u8], b: &[u8]) -> bool {
    let mut counts = [0i16; 26];
    for &byte in a {
        if byte.is_ascii_lowercase() {
            counts[(byte - b'a') as usize] += 1;
        }
    }
    for &byte in b {
        if byte.is_ascii_lowercase() {
            counts[(byte - b'a') as usize] -= 1;
        }
    }
    let mut pos = 0i16;
    let mut neg = 0i16;
    for c in counts {
        if c > 0 {
            pos += c;
            if pos > 2 {
                return true;
            }
        } else if c < 0 {
            neg -= c;
            if neg > 2 {
                return true;
            }
        }
    }
    false
}

fn damerau_levenshtein_le(a: &str, b: &str, max_dist: usize) -> bool {
    if a.is_ascii() && b.is_ascii() {
        let ab = a.as_bytes();
        let bb = b.as_bytes();
        if max_dist == 1 {
            return edit_dist_le_1(ab, bb);
        }
        if edit_dist_le_1(ab, bb) {
            return true;
        }
        let mut start = 0;
        let min_len = ab.len().min(bb.len());
        while start < min_len && ab[start] == bb[start] {
            start += 1;
        }
        let mut a_end = ab.len();
        let mut b_end = bb.len();
        while a_end > start && b_end > start && ab[a_end - 1] == bb[b_end - 1] {
            a_end -= 1;
            b_end -= 1;
        }
        let sa = &ab[start..a_end];
        let sb = &bb[start..b_end];
        if sa.len().abs_diff(sb.len()) > 2 {
            return false;
        }
        if sa.len() <= 256 && sb.len() <= 256 && ascii_freq_dist_gt_2(sa, sb) {
            return false;
        }
        if osa_le_2_stripped(sa, sb) {
            return true;
        }
        // True Damerau-Levenshtein can only be <= 2 while OSA > 2 when all edits overlap
        // within a stripped core of length <= 3 (e.g. "ca" <-> "abc").
        if sa.len() <= 3 && sb.len() <= 3 {
            return strsim::damerau_levenshtein(a, b) <= max_dist;
        }
        return false;
    }
    strsim::damerau_levenshtein(a, b) <= max_dist
}

fn jaro_winkler_fast(a: &str, b: &str) -> f64 {
    if !a.is_ascii() || !b.is_ascii() || a.len() > 256 || b.len() > 256 {
        return strsim::jaro_winkler(a, b);
    }
    let a = a.as_bytes();
    let b = b.as_bytes();
    let a_len = a.len();
    let b_len = b.len();
    if a_len == 0 && b_len == 0 {
        return 1.0;
    }
    if a_len == 0 || b_len == 0 {
        return 0.0;
    }
    let search_range = (a_len.max(b_len) / 2).saturating_sub(1);
    let mut b_consumed = [false; 256];
    let mut a_matched = [false; 256];
    let mut matches = 0usize;
    for (i, &ac) in a.iter().enumerate() {
        let start = i.saturating_sub(search_range);
        let end = (i + search_range + 1).min(b_len);
        for j in start..end {
            if !b_consumed[j] && ac == b[j] {
                b_consumed[j] = true;
                a_matched[i] = true;
                matches += 1;
                break;
            }
        }
    }
    if matches == 0 {
        return 0.0;
    }
    let mut transpositions = 0usize;
    let mut b_idx = 0usize;
    for (i, &matched) in a_matched[..a_len].iter().enumerate() {
        if !matched {
            continue;
        }
        while !b_consumed[b_idx] {
            b_idx += 1;
        }
        if a[i] != b[b_idx] {
            transpositions += 1;
        }
        b_idx += 1;
    }
    let m = matches as f64;
    let jaro =
        (m / a_len as f64 + m / b_len as f64 + (m - (transpositions / 2) as f64) / m) / 3.0;
    if jaro <= 0.7 {
        return jaro;
    }
    let mut prefix = 0usize;
    for (&ac, &bc) in a.iter().zip(b.iter()).take(4) {
        if ac == bc {
            prefix += 1;
        } else {
            break;
        }
    }
    let mut jw = jaro + 0.1 * (prefix as f64) * (1.0 - jaro);
    if jw > 1.0 {
        jw = 1.0;
    }
    jw
}

#[inline]
fn dedup_key(entry: &Entry) -> Option<(&'static str, &str)> {
    (matches!(
        entry.kind,
        EntryKind::Application | EntryKind::File | EntryKind::Extension
    ) && !entry.target.is_empty())
    .then(|| (entry.kind.as_str(), entry.target.as_str()))
}

#[derive(Default)]
pub struct SearchIndex {
    entries: Vec<Entry>,
    terms: Vec<Terms>,
    alias_cache: Mutex<HashMap<String, String>>,
}

struct TokenTerm {
    text: String,
    mask: u64,
    char_len: usize,
}

struct Terms {
    title: String,
    title_mask: u64,
    title_char_len: usize,
    title_first_char: Option<char>,
    subtitle: String,
    subtitle_mask: u64,
    body: String,
    body_mask: u64,
    pinyin: String,
    initials: String,
    words: String,
    tokens: Vec<TokenTerm>,
}

struct QueryToken<'a> {
    text: &'a str,
    mask: u64,
    char_len: usize,
    max_dist: usize,
}

struct RankedEntry<'a> {
    score: i64,
    favorite: bool,
    launches: i64,
    last_used: i64,
    index: usize,
    entry: &'a Entry,
}

impl SearchIndex {
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn update(&mut self, entries: Vec<Entry>) {
        if self.entries == entries {
            return;
        }
        self.terms = entries
            .iter()
            .map(|entry| {
                let title = normalized(&entry.title);
                let title_is_ascii = title.is_ascii();
                let title_mask = char_mask(&title);
                let title_char_len = if title_is_ascii {
                    title.len()
                } else {
                    title.chars().count()
                };
                let title_first_char = title.chars().next();
                let (pinyin, initials) = if title_is_ascii {
                    let mut pinyin = String::with_capacity(title.len());
                    for b in title.bytes() {
                        if b.is_ascii_alphanumeric() {
                            pinyin.push(b as char);
                        }
                    }
                    (pinyin, String::new())
                } else {
                    let mut pinyin = String::with_capacity(title.len());
                    let mut initials = String::with_capacity(title.len());
                    let mut has_pinyin = false;
                    for ch in title.chars() {
                        if let Some(syllable) = ch.to_pinyin() {
                            let plain = syllable.plain();
                            pinyin.push_str(plain);
                            if let Some(first) = plain.chars().next() {
                                initials.push(first);
                            }
                            has_pinyin = true;
                        } else if ch.is_alphanumeric() {
                            pinyin.push(ch);
                            initials.push(ch);
                        }
                    }
                    if !has_pinyin {
                        initials.clear();
                        initials.shrink_to_fit();
                    }
                    (pinyin, initials)
                };
                let mut words = String::new();
                let mut tokens: Vec<TokenTerm> = Vec::new();
                for word in title
                    .split(|ch: char| !ch.is_alphanumeric())
                    .filter(|w| !w.is_empty())
                {
                    if let Some(first) = word.chars().next() {
                        words.push(first);
                    }
                    if !tokens.iter().any(|existing| existing.text == word) {
                        let char_len = if word.is_ascii() {
                            word.len()
                        } else {
                            word.chars().count()
                        };
                        tokens.push(TokenTerm {
                            text: word.to_owned(),
                            mask: char_mask(word),
                            char_len,
                        });
                    }
                }
                let subtitle = normalized(&entry.subtitle);
                let subtitle_mask = if subtitle.is_empty() {
                    0
                } else {
                    char_mask(&subtitle)
                };
                let body = if entry.kind == EntryKind::Note {
                    normalized(&entry.target)
                } else {
                    String::new()
                };
                let body_mask = if body.is_empty() { 0 } else { char_mask(&body) };
                Terms {
                    title,
                    title_mask,
                    title_char_len,
                    title_first_char,
                    subtitle,
                    subtitle_mask,
                    body,
                    body_mask,
                    pinyin,
                    initials,
                    words,
                    tokens,
                }
            })
            .collect();
        self.entries = entries;
    }

    pub fn search(
        &self,
        query: &str,
        limit: usize,
        usage: &HashMap<String, LauncherUsage>,
        preferences: &HashMap<String, LauncherPreference>,
    ) -> Vec<Entry> {
        if limit == 0 || self.entries.is_empty() {
            return Vec::new();
        }
        let query = normalized(query.trim());
        let mut disabled_ids: HashSet<&str> = HashSet::new();
        let mut alias_scores: HashMap<&str, i64> = HashMap::new();
        if !preferences.is_empty() {
            let mut cache_guard = None;
            for (id, pref) in preferences {
                if pref.disabled {
                    disabled_ids.insert(id.as_str());
                    continue;
                }
                if query.is_empty() || pref.alias.is_empty() {
                    continue;
                }
                let score = if is_already_normalized_ascii(&pref.alias) {
                    if pref.alias == query {
                        Some(1100)
                    } else if pref.alias.starts_with(&query) {
                        Some(780)
                    } else {
                        None
                    }
                } else {
                    let cache = cache_guard.get_or_insert_with(|| {
                        self.alias_cache
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                    });
                    if cache.len() > 4096 && !cache.contains_key(&pref.alias) {
                        cache.clear();
                    }
                    let norm_alias = cache
                        .entry(pref.alias.clone())
                        .or_insert_with(|| normalized(&pref.alias));
                    if *norm_alias == query {
                        Some(1100)
                    } else if !norm_alias.is_empty() && norm_alias.starts_with(&query) {
                        Some(780)
                    } else {
                        None
                    }
                };
                if let Some(score) = score {
                    alias_scores.insert(id.as_str(), score);
                }
            }
        }

        let mut scored: Vec<(i64, usize)> = Vec::new();
        if query.is_empty() {
            scored.reserve(self.entries.len());
            for (idx, entry) in self.entries.iter().enumerate() {
                if !disabled_ids.is_empty() && disabled_ids.contains(entry.id.as_str()) {
                    continue;
                }
                scored.push((0, idx));
            }
        } else {
            let tokens: Vec<QueryToken<'_>> = query
                .split_whitespace()
                .map(|part| {
                    let char_len = if part.is_ascii() {
                        part.len()
                    } else {
                        part.chars().count()
                    };
                    let max_dist = if char_len >= 8 {
                        2
                    } else if char_len >= 4 {
                        1
                    } else {
                        0
                    };
                    QueryToken {
                        text: part,
                        mask: char_mask(part),
                        char_len,
                        max_dist,
                    }
                })
                .collect();
            let compact_owned: Option<String> = (tokens.len() > 1)
                .then(|| query.chars().filter(|ch| !ch.is_whitespace()).collect());
            let compact: &str = compact_owned.as_deref().unwrap_or(query.as_str());
            let query_mask = char_mask(&query);
            let query_char_len = if query.is_ascii() {
                query.len()
            } else {
                query.chars().count()
            };
            let query_first_char = query.chars().next();
            let has_fuzzy_token =
                query.len() <= 256 && tokens.iter().any(|t| t.max_dist > 0);
            let allow_jw = query.len() <= 256 && tokens.len() == 1;
            let track_cap = limit < self.entries.len();

            let mut seen_ge_500: HashSet<(&'static str, &str)> = HashSet::new();
            let mut distinct_ge_500 = 0usize;
            let mut fallback_indices: Vec<usize> = Vec::new();

            for (idx, (entry, terms)) in self.entries.iter().zip(&self.terms).enumerate() {
                if !disabled_ids.is_empty() && disabled_ids.contains(entry.id.as_str()) {
                    continue;
                }
                let alias_score = if alias_scores.is_empty() {
                    None
                } else {
                    alias_scores.get(entry.id.as_str()).copied()
                };
                let score = if alias_score == Some(1100) {
                    1100
                } else if (terms.title_mask & query_mask) == query_mask {
                    if terms.title == query {
                        1000
                    } else if terms.title.starts_with(&query) {
                        800
                    } else if alias_score == Some(780) {
                        780
                    } else if terms.tokens.iter().any(|word| word.text == query) {
                        720
                    } else if !tokens.is_empty()
                        && tokens.iter().all(|part| {
                            terms
                                .tokens
                                .iter()
                                .any(|word| word.text.starts_with(part.text))
                        })
                    {
                        680
                    } else if terms.title.contains(&query) {
                        600
                    } else if !compact.is_empty()
                        && (terms.pinyin.starts_with(compact)
                            || (!terms.initials.is_empty()
                                && terms.initials.starts_with(compact))
                            || terms.words == compact)
                    {
                        550
                    } else if tokens.len() > 1
                        && tokens.iter().all(|part| terms.title.contains(part.text))
                    {
                        500
                    } else {
                        0
                    }
                } else if alias_score == Some(780) {
                    780
                } else if !compact.is_empty()
                    && (terms.pinyin.starts_with(compact)
                        || (!terms.initials.is_empty() && terms.initials.starts_with(compact))
                        || terms.words == compact)
                {
                    550
                } else {
                    0
                };

                if score >= 500 {
                    scored.push((score, idx));
                    if track_cap && distinct_ge_500 < limit {
                        if let Some(key) = dedup_key(entry) {
                            if seen_ge_500.insert(key) {
                                distinct_ge_500 += 1;
                            }
                        } else {
                            distinct_ge_500 += 1;
                        }
                    }
                } else if !track_cap || distinct_ge_500 < limit {
                    fallback_indices.push(idx);
                }
            }

            if !track_cap || distinct_ge_500 < limit {
                let mut seen_ge_260 = seen_ge_500;
                let mut distinct_ge_260 = distinct_ge_500;
                let mut jw_candidates: Vec<usize> = Vec::new();

                for idx in fallback_indices {
                    let entry = &self.entries[idx];
                    let terms = &self.terms[idx];
                    let score = if has_fuzzy_token
                        && tokens.iter().all(|part| {
                            terms.tokens.iter().any(|word| {
                                word.text.starts_with(part.text)
                                    || (part.max_dist > 0
                                        && word.text.len() <= 128
                                        && part.text.len().abs_diff(word.text.len()) <= 2
                                        && part.char_len.abs_diff(word.char_len) <= part.max_dist
                                        && (word.mask & !part.mask).count_ones() as usize
                                            <= part.max_dist
                                        && (part.mask & !word.mask).count_ones() as usize
                                            <= part.max_dist
                                        && damerau_levenshtein_le(
                                            &word.text,
                                            part.text,
                                            part.max_dist,
                                        ))
                            })
                        }) {
                        440
                    } else if (terms.subtitle_mask & query_mask) == query_mask
                        && terms.subtitle.contains(&query)
                    {
                        300
                    } else if !terms.body.is_empty()
                        && (terms.body_mask & query_mask) == query_mask
                        && terms.body.contains(&query)
                    {
                        260
                    } else {
                        0
                    };

                    if score >= 260 {
                        scored.push((score, idx));
                        if track_cap && distinct_ge_260 < limit {
                            if let Some(key) = dedup_key(entry) {
                                if seen_ge_260.insert(key) {
                                    distinct_ge_260 += 1;
                                }
                            } else {
                                distinct_ge_260 += 1;
                            }
                        }
                    } else if allow_jw && (!track_cap || distinct_ge_260 < limit) {
                        jw_candidates.push(idx);
                    }
                }

                if allow_jw && (!track_cap || distinct_ge_260 < limit) && !jw_candidates.is_empty()
                {
                    let mut bit_counts = [0u16; 64];
                    for ch in query.chars() {
                        let bit_idx = char_bit(ch).trailing_zeros() as usize;
                        bit_counts[bit_idx] = bit_counts[bit_idx].saturating_add(1);
                    }
                    let mut query_bits = [(0u64, 0u16); 64];
                    let mut query_bits_len = 0usize;
                    for (bit_idx, &count) in bit_counts.iter().enumerate() {
                        if count > 0 {
                            query_bits[query_bits_len] = (1u64 << bit_idx, count);
                            query_bits_len += 1;
                        }
                    }
                    let active_bits = &query_bits[..query_bits_len];
                    for idx in jw_candidates {
                        let terms = &self.terms[idx];
                        let l1 = terms.title_char_len;
                        let l2 = query_char_len;
                        if l1 == 0 || l2 == 0 {
                            continue;
                        }
                        let sum = l1 + l2;
                        let prod = l1 * l2;
                        if 10 * l1.min(l2) * sum <= 11 * prod {
                            continue;
                        }
                        let mut missing = 0usize;
                        for &(bit, count) in active_bits {
                            if (terms.title_mask & bit) == 0 {
                                missing += count as usize;
                            }
                        }
                        let m_upper = l1.min(l2.saturating_sub(missing));
                        if 10 * m_upper * sum <= 11 * prod {
                            continue;
                        }
                        if terms.title_first_char != query_first_char
                            && 25 * m_upper * sum < 29 * prod
                        {
                            continue;
                        }
                        let score = (jaro_winkler_fast(&terms.title, &query) * 250.0) as i64;
                        if score >= 180 {
                            scored.push((score, idx));
                        }
                    }
                }
            }
        }

        let has_usage = !usage.is_empty();
        let mut ranked: Vec<RankedEntry<'_>> = scored
            .into_iter()
            .map(|(score, index)| {
                let entry = &self.entries[index];
                let used = if has_usage {
                    usage.get(&entry.id).copied().unwrap_or_default()
                } else {
                    LauncherUsage::default()
                };
                RankedEntry {
                    score,
                    favorite: used.favorite,
                    launches: used.launches,
                    last_used: used.last_used,
                    index,
                    entry,
                }
            })
            .collect();

        let cmp = |a: &RankedEntry<'_>, b: &RankedEntry<'_>| {
            b.score
                .cmp(&a.score)
                .then_with(|| b.favorite.cmp(&a.favorite))
                .then_with(|| b.launches.cmp(&a.launches))
                .then_with(|| b.last_used.cmp(&a.last_used))
                .then_with(|| a.entry.title.cmp(&b.entry.title))
                .then_with(|| a.entry.id.cmp(&b.entry.id))
                .then_with(|| a.index.cmp(&b.index))
        };

        let mut seen = HashSet::new();
        let mut out = Vec::with_capacity(limit.min(ranked.len()));
        if limit < ranked.len() && ranked.len() > limit.saturating_mul(2) {
            let window = limit.saturating_add(limit / 4).min(ranked.len());
            ranked.select_nth_unstable_by(window - 1, cmp);
            ranked[..window].sort_unstable_by(cmp);
            for item in &ranked[..window] {
                if dedup_key(item.entry).is_none_or(|key| seen.insert(key)) {
                    out.push(item.entry.clone());
                    if out.len() >= limit {
                        return out;
                    }
                }
            }
            ranked[window..].sort_unstable_by(cmp);
            for item in &ranked[window..] {
                if dedup_key(item.entry).is_none_or(|key| seen.insert(key)) {
                    out.push(item.entry.clone());
                    if out.len() >= limit {
                        break;
                    }
                }
            }
            return out;
        }

        ranked.sort_unstable_by(cmp);
        for item in ranked {
            if dedup_key(item.entry).is_none_or(|key| seen.insert(key)) {
                out.push(item.entry.clone());
                if out.len() >= limit {
                    break;
                }
            }
        }
        out
    }
}

fn arithmetic_operand(expression: &str, functions: bool) -> Option<f64> {
    if expression.len() > 512 { return None; }
    fn power(left: &evalexpr::Node, exponent: f64, depth: usize, functions: bool) -> Option<f64> {
        if depth > 32 || !exponent.is_finite() { return None; }
        // Raycast associates exponent chains rightward; parenthesized roots stay intact.
        if let (evalexpr::Operator::Exp, [base, next]) = (left.operator(), left.children()) {
            power(base, evaluate(next, depth + 1, functions)?.powf(exponent), depth + 1, functions)
        } else {
            Some(evaluate(left, depth + 1, functions)?.powf(exponent))
        }
    }
    fn argument(node: &evalexpr::Node, depth: usize) -> Option<evalexpr::Value> {
        use evalexpr::{Operator, Value};
        if depth > 32 { return None; }
        match (node.operator(), node.children()) {
            (Operator::Const { value: Value::Float(value) }, []) if !value.is_finite() => None,
            (Operator::Const { value }, []) => Some(value.clone()),
            (Operator::RootNode, [child]) => argument(child, depth + 1),
            (Operator::Tuple, children) => Some(Value::Tuple(children.iter()
                .map(|child| argument(child, depth + 1)).collect::<Option<Vec<_>>>()?)),
            _ => {
                if !matches!(node.operator(), Operator::FunctionIdentifier { .. }) {
                    if let Some(value) = evaluate(node, depth + 1, true) {
                        return Some(if value.fract() == 0. && value >= i64::MIN as f64 && value < -(i64::MIN as f64) {
                            Value::Int(value as i64)
                        } else { Value::Float(value) });
                    }
                }
                let mut call = node.clone();
                for child in call.children_mut() {
                    let value = argument(child, depth + 1)?;
                    child.children_mut().clear();
                    *child.operator_mut() = Operator::Const { value };
                }
                let value = call.eval().ok()?;
                if matches!(&value, Value::Float(number) if !number.is_finite()) { return None; }
                Some(value)
            }
        }
    }
    fn evaluate(node: &evalexpr::Node, depth: usize, functions: bool) -> Option<f64> {
        use evalexpr::{Operator, Value};
        if depth > 32 { return None; }
        let children = node.children();
        let value = match (node.operator(), children) {
            (Operator::Const { value: Value::Int(value) }, []) => *value as f64,
            (Operator::Const { value: Value::Float(value) }, []) => *value,
            (Operator::RootNode, [child]) => evaluate(child, depth + 1, functions)?,
            (Operator::Neg, [child]) => -evaluate(child, depth + 1, functions)?,
            (Operator::Exp, [left, right]) => power(left, evaluate(right, depth + 1, functions)?, depth + 1, functions)?,
            (Operator::FunctionIdentifier { .. }, _) if functions => argument(node, depth + 1)?.as_number().ok()?,
            (operator, [left, right]) => {
                let left = evaluate(left, depth + 1, functions)?;
                let right = evaluate(right, depth + 1, functions)?;
                match operator {
                    Operator::Add => left + right,
                    Operator::Sub => left - right,
                    Operator::Mul => left * right,
                    Operator::Div if right != 0. => left / right,
                    Operator::Mod if right != 0. => left % right,
                    _ => return None,
                }
            }
            _ => return None,
        };
        value.is_finite().then_some(value)
    }
    // Real division also applies when both literals are integers.
    let mut nesting = 0_usize;
    let (mut quoted, mut escaped) = (false, false);
    for byte in expression.bytes() {
        if quoted {
            if escaped { escaped = false; }
            else if byte == b'\\' { escaped = true; }
            else if byte == b'"' { quoted = false; }
            continue;
        }
        match byte {
            b'"' => quoted = true,
            b'(' => { nesting += 1; if nesting > 32 { return None; } }
            b')' => nesting = nesting.checked_sub(1)?,
            _ => {}
        }
    }
    if nesting != 0 { return None; }
    evaluate(&evalexpr::build_operator_tree(expression).ok()?, 0, functions)
}

fn ratio_percentage(expression: &str) -> Option<String> {
    use num_traits::Zero;
    if expression.len() > 512 { return None; }
    if !expression.contains('%')
        && !expression
            .as_bytes()
            .windows(7)
            .any(|window| window.eq_ignore_ascii_case(b"percent"))
    {
        return None;
    }
    let expression = expression.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase();
    let value = if let Some(operand) = expression.strip_suffix(" is what %")
        .or_else(|| expression.strip_suffix(" is what percent"))
        .or_else(|| expression.strip_suffix(" as %"))
        .or_else(|| expression.strip_suffix(" as percent")) {
        crate::calculator_functions::value(operand)?
    } else {
        let (left, right) = expression.split_once(" is what % of ")
            .or_else(|| expression.split_once(" as % of "))?;
        let (left, right) = if let Some(symbol) = ["$", "€"].into_iter().find(|symbol| left.starts_with(symbol) && right.starts_with(symbol)) {
            (crate::calculator_functions::value(left.strip_prefix(symbol)?)?, crate::calculator_functions::value(right.strip_prefix(symbol)?)?)
        } else if let (Some(left), Some(right)) = (crate::calculator_functions::value(left), crate::calculator_functions::value(right)) {
            (left, right)
        } else {
            let left: Vec<_> = left.split_whitespace().collect();
            let right: Vec<_> = right.split_whitespace().collect();
            let ([amount, unit], [denominator, target_unit]) = (left.as_slice(), right.as_slice()) else { return None; };
            let amount = crate::calculator_functions::value(amount)?;
            let denominator = crate::calculator_functions::value(denominator)?;
            let (kind, factor, offset) = crate::conversion::exact_unit(unit)?;
            let (target_kind, target_factor, target_offset) = crate::conversion::exact_unit(target_unit)?;
            if kind != target_kind { return None; }
            let base = denominator * target_factor + target_offset;
            let right = crate::calculator_money::decimal_value((base - offset) / factor)?;
            (amount, right)
        };
        if right.is_zero() { return None; }
        crate::calculator_money::decimal_value(left / right)?
    };
    let value = value * num_bigint::BigInt::from(100);
    Some(format!("{}%", crate::calculator_money::format_percentage(&value)?))
}

#[inline]
fn may_be_calculator_expression(expression: &str) -> bool {
    let bytes = expression.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    let mut has_ws = false;
    for &b in bytes {
        if !b.is_ascii()
            || b.is_ascii_digit()
            || matches!(
                b,
                b'+' | b'-'
                    | b'*'
                    | b'/'
                    | b'%'
                    | b'^'
                    | b'!'
                    | b'('
                    | b')'
                    | b','
                    | b'.'
                    | b'#'
                    | b'$'
                    | b'@'
                    | b'"'
                    | b'\''
                    | b'_'
                    | b':'
            )
        {
            return true;
        }
        if b.is_ascii_whitespace() {
            has_ws = true;
        }
    }
    if !has_ws {
        return expression.eq_ignore_ascii_case("epoch")
            || expression.eq_ignore_ascii_case("quarter");
    }
    crate::calculator_dates::could_be_date_expression(expression)
        || crate::calculator_colors::may_be_color_expression(expression)
        || matches!(
            expression.split_ascii_whitespace().next(),
            Some("pi" | "tau" | "phi")
        )
        || expression
            .as_bytes()
            .get(.."molar mass ".len())
            .is_some_and(|head| head.eq_ignore_ascii_case(b"molar mass "))
}

pub fn calculator_entry(query: &str) -> Option<Entry> {
    let query = query.trim();
    let explicit = query.starts_with('=');
    let expression = query.strip_prefix('=').unwrap_or(query).trim();
    if !explicit && !may_be_calculator_expression(expression) {
        return None;
    }
    let original = expression;
    if let Some(result) = crate::calculator_colors::calculate(original) {
        return Some(Entry {
            id: format!("calculator:{original}"),
            kind: EntryKind::Calculator,
            title: result.clone(),
            subtitle: format!("Copy result · {original}"),
            target: result,
        });
    }
    let normalized = crate::calculator_grammar::normalize_commas(expression)?;
    let expression = normalized.as_ref();
    if let Some(result) = crate::calculator_dates::calculate(expression) {
        return Some(Entry {
            id: format!("calculator:{original}"),
            kind: EntryKind::Calculator,
            title: result.clone(),
            subtitle: format!("Copy result · {original}"),
            target: result,
        });
    }
    let decimal_comma = original.contains(',') && !original.contains('.')
        && original.trim_start_matches(['+', '-']).chars().all(|ch| ch.is_ascii_digit() || ch == ',')
        && expression.contains('.');
    if crate::calculator_implicit::rejects_radix_percent(expression) { return None; }
    let science = crate::calculator_science::claims(expression)
        .then(|| crate::calculator_science::calculate(expression));
    let implicit = crate::calculator_implicit::normalize(expression)
        .filter(|(_, changed)| *changed);
    let factorial = crate::calculator_factorial::claims(expression)
        .then(|| crate::calculator_factorial::calculate(expression));
    let expression = implicit.as_ref().map_or(expression, |(text, _)| text.as_str());
    let (target, title) = if let Some(result) = science {
        let result = result?;
        (result.clone(), result)
    } else if let Some(result) = factorial {
        let result = result?;
        (result.clone(), result)
    } else if implicit.is_some() {
        let result = (crate::calculator_dimensions::claims(expression).then(|| crate::calculator_dimensions::calculate(expression)).flatten())
            .or_else(|| crate::calculator_functions::calculate(expression))
            .or_else(|| crate::calculator_bases::calculate(expression))
            .or_else(|| crate::calculator_money::calculate(expression))
            .or_else(|| crate::calculator_functions::arithmetic(expression))?;
        (result.clone(), result)
    } else if crate::calculator_rates::claims(expression) {
        let result = crate::calculator_rates::calculate(expression)?;
        (result.clone(), result)
    } else if let Some(result) = crate::calculator_functions::standalone_meters(expression) {
        (result.clone(), result)
    } else if crate::calculator_dimensions::claims(expression) {
        let result = crate::calculator_dimensions::calculate(expression)
            .or_else(|| crate::calculator_functions::quantity_calculate(expression))?;
        (result.clone(), result)
    } else if let Some(result) = ratio_percentage(expression) {
        (result.clone(), result)
    } else if let Some(result) = crate::calculator_money::calculate(expression) {
        (result.clone(), result)
    } else if let Some((target, unit)) = crate::conversion::exact_conversion(expression) {
        (target.replace(',', ""), format!("{target} {unit}"))
    } else if let Some(result) = {
        let claimed = crate::calculator_bases::claims(expression);
        if claimed || expression.contains("to") {
            let calculated = crate::calculator_bases::calculate(expression);
            if claimed && calculated.is_none() {
                return None;
            }
            calculated
        } else {
            None
        }
    } {
        (result.clone(), result)
    } else if let Some(result) = crate::calculator_functions::quantity_calculate(expression) {
        (result.clone(), result)
    } else if crate::calculator_functions::claims(expression) {
        let result = crate::calculator_functions::calculate(expression).or_else(|| {
            if !(explicit || expression.starts_with(|ch: char| ch.is_ascii_digit() || "(-+.".contains(ch)))
                || !crate::calculator_functions::allows_legacy(expression) { return None; }
            let value = num_rational::BigRational::from_float(arithmetic_operand(expression, true)?)?;
            crate::calculator_money::format_number(&value)
        })?;
        (result.clone(), result)
    } else {
        // Ordinary titles and numeric application names must remain searchable.
        if !explicit && !decimal_comma && (!expression.starts_with(|ch: char| ch.is_ascii_digit() || "(-+.".contains(ch))
            || !expression.chars().any(|ch| "+-*/%^".contains(ch))) { return None; }
        let target = crate::calculator_money::arithmetic(expression).or_else(|| {
            crate::calculator_functions::arithmetic(expression)
        }).or_else(|| {
            if !crate::calculator_functions::allows_legacy(expression) { return None; }
            let value = num_rational::BigRational::from_float(arithmetic_operand(expression, true)?)?;
            crate::calculator_money::format_number(&value)
        })?;
        (target.clone(), target)
    };
    Some(Entry { id: format!("calculator:{original}"), kind: EntryKind::Calculator,
        title, subtitle: format!("Copy result · {original}"), target })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn entry(id: &str, title: &str) -> Entry {
        Entry { id: id.into(), title: title.into(), kind: EntryKind::Application, subtitle: String::new(), target: String::new() }
    }
    #[test]
    fn chinese_initials_aliases_and_usage_share_one_ranking_without_hiding_exact_matches() {
        let mut index = SearchIndex::default();
        index.update(vec![entry("wechat", "微信"), entry("code", "Visual Studio Code"),
            entry("b", "Tool Beta"), entry("a", "Tool Alpha"), entry("exact", "Tool")]);
        let usage = HashMap::from([("b".into(), LauncherUsage { launches: 30, ..Default::default() })]);
        let prefs = HashMap::from([("wechat".into(), LauncherPreference { alias: "chat".into(), hotkey: String::new(), ..Default::default() })]);
        for query in ["weixin", "wei xin", "wx", "chat"] {
            assert_eq!(index.search(query, 1, &usage, &prefs)[0].id, "wechat", "{query}");
        }
        assert_eq!(index.search("vsc", 1, &usage, &prefs)[0].id, "code");
        assert_eq!(index.search("tool", 3, &usage, &prefs).iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["exact", "b", "a"]);
        index.update(vec![entry("wechat", "Mail")]);
        assert!(index.search("weixin", 1, &usage, &HashMap::new()).is_empty());
    }
    #[test]
    fn arithmetic_without_prefix_preserves_application_names_and_invalid_inputs() {
        assert_eq!(calculator_entry("2 + 3 * 4").unwrap().target, "14");
        assert_eq!(calculator_entry("=2+3").unwrap().target, "5");
        for query in ["1Password", "Visual Studio Code", "2+", "=1/0", "2026"] {
            assert!(calculator_entry(query).is_none(), "{query}");
        }
    }

    #[test]
    fn native_functions_and_bases_share_search_routing() {
        for (query, expected) in [("sqrt(1/4)", "0.5"), ("round(1.005,2)", "1.01"),
            ("sum(1,2,3)*2", "12"), ("255 to hex", "0xFF"), ("0xff to decimal", "255"),
            ("255 to base 7", "513")] {
            for input in [query.to_owned(), format!("= {query}")] {
                let entry = calculator_entry(&input).expect(&input);
                assert_eq!(entry.kind, EntryKind::Calculator);
                assert_eq!(entry.title, expected, "{input}");
                assert_eq!(entry.target, expected, "{input}");
            }
        }
        for query in ["sum(1)", "=sum(1)", "average(1)", "sqrt(-1)", "log(0)",
            "sum(1,2) extra", "255 to hex extra", "0xff to km", "sqrt", "Sum App"] {
            assert!(calculator_entry(query).is_none(), "{query}");
        }
        assert_eq!(calculator_entry("=len(\"sqrt(4)\")").unwrap().target, "7");
        assert_eq!(calculator_entry("=max(len(\"abc\"),2)").unwrap().target, "3");
        assert_eq!(calculator_entry("=max(math::sqrt(4),2)").unwrap().target, "2");
        assert_eq!(calculator_entry("2+max(len(\"abc\"),2)").unwrap().target, "5");
    }

    #[test]
    fn commas_preserve_source_and_do_not_claim_application_names_or_legacy_arities() {
        let row = calculator_entry("= SIN (1,2)").unwrap();
        assert_eq!(row.title, "0.932039086");
        assert_eq!(row.id, "calculator:SIN (1,2)");
        assert_eq!(row.subtitle, "Copy result · SIN (1,2)");
        for query in ["1,234", "123,456", "1,234.5", "1Password", "Sum App", "s in(1,2)",
            "=math::sqrt(1,2)", "=max(math::sqrt(1,2),3)"] {
            assert!(calculator_entry(query).is_none(), "{query}");
        }
        for (query, expected) in [("1,2", "1.2"), ("1,2345", "1.2345"), ("0,5", "0.5"),
            ("-1,2", "-1.2"), ("1234,567", "1,234.567")] {
            assert_eq!(calculator_entry(query).unwrap().title, expected, "{query}");
        }
        assert_eq!(calculator_entry("=len(\"1,234\")").unwrap().target, "5");
        assert_eq!(calculator_entry("=max(math::sqrt(4),2)").unwrap().target, "2");
    }

    #[test]
    fn prefixed_arithmetic_and_unit_lists_share_search_copy_targets() {
        for (query, expected) in [
            ("0xFF+1", "0x100"), ("0b10+0x10", "0b10010"),
            ("0x10/3", "5.3333333333"), ("0xF xor 0x3", "0xC"),
            ("(0xF+1) to decimal", "16"),
            ("max(2hours 30min,200min)", "3 hours 20 min"),
            ("sum(1h,30min)", "1.5 hours"),
            ("sum(30min,1h)", "90 min"),
            ("sum(1h,sum(30min,15min))", "1.75 hours"),
            ("max(1h,30min) to min", "60 min"),
            ("round(1.25h,1)", "1.3 hours"),
            ("sum(1kg,500g)", "1.5 kg"),
        ] {
            for input in [query.to_owned(), format!("= {query}")] {
                let entry = calculator_entry(&input).expect(&input);
                assert_eq!(entry.kind, EntryKind::Calculator);
                assert_eq!(entry.title, expected, "{input}");
                assert_eq!(entry.target, expected, "{input}");
            }
        }
        for query in ["0xG+1", "0b2+1", "0xF/0", "0xF+1 trailing",
            "max(1h,2kg)", "sum(1m,2s)", "sum(1h,30min) trailing",
            "1Password", "0xTools", "Max Hours", "Sum App"] {
            assert!(calculator_entry(query).is_none(), "{query}");
        }
        assert_eq!(calculator_entry("=len(\"0xFF\")").unwrap().target, "4");
    }

    #[test]
    fn ordinary_arithmetic_uses_real_division_and_right_associated_powers() {
        for (query, expected) in [
            ("1/8", "0.125"), ("5/2", "2.5"), ("1+1/8", "1.125"),
            ("2^3^2", "512"), ("(2^3)^2", "64"), ("2^(3^2)", "512"),
            ("-2^2", "-4"), ("(-2)^2", "4"), ("2^-2", "0.25"),
            ("2^(-2)", "0.25"), ("2^3^2/8", "64"),
            ("9^0.5", "3"), ("2^0.5", "1.4142135624"),
            ("0.1+0.2", "0.3"), ("1/3", "0.3333333333"),
            ("1e3/8", "125"), ("9007199254740993+1", "9.0071992547P"),
            ("5%2", "1"), ("2^0.5^2", "1.189207115"),
        ] {
            for input in [query.to_owned(), format!("= {query}")] {
                let result = calculator_entry(&input).expect(&input);
                assert_eq!(result.title, expected, "{input}");
                assert_eq!(result.target, expected, "{input}");
            }
        }
        for query in ["1/0", "0/0", "0^-1", "(-2)^0.5", "2^1024",
            "1e308*1e308", "2+", "1Password", "2026", "1+true", "=NaN"] {
            assert!(calculator_entry(query).is_none(), "{query}");
        }
        assert!(calculator_entry(&format!("1+{}2", " ".repeat(512))).is_none());
        assert!(calculator_entry(&format!("{}1+2{}", "(".repeat(40), ")".repeat(40))).is_none());
        assert_eq!(calculator_entry("=math::sqrt(4)").unwrap().target, "2");
        assert_eq!(calculator_entry("=math::sqrt(1/4)").unwrap().target, "0.5");
        assert_eq!(calculator_entry("=math::sqrt(2^3^2)").unwrap().target, "22.627416998");
        assert_eq!(calculator_entry("=math::sqrt(math::sqrt(4)^3^2)").unwrap().target, "22.627416998");
        assert_eq!(calculator_entry("=math::pow(2, 1/2)").unwrap().target, "1.4142135624");
        assert_eq!(calculator_entry("=bitand(1+1, 3)").unwrap().target, "2");
        assert_eq!(calculator_entry("=if(1<2, 1, 2)").unwrap().target, "1");
        assert_eq!(calculator_entry("=if(1!=2,1,0)").unwrap().target, "1");
        assert_eq!(calculator_entry("=if(1!=1,1,0)").unwrap().target, "0");
        assert_eq!(calculator_entry("=len(\"a\"+\"b\")").unwrap().target, "2");
        assert_eq!(calculator_entry("=len(\"(\")").unwrap().target, "1");
        assert_eq!(calculator_entry("=len(\")\")").unwrap().target, "1");
        assert_eq!(calculator_entry("=len(\"\\\"(\")").unwrap().target, "2");
        assert!(calculator_entry("=if(1e308*1e308>1,1,0)").is_none());
        assert_eq!(calculator_entry("2+math::sqrt(4)/8").unwrap().target, "2.25");
    }

    #[test]
    fn unit_conversions_do_not_require_an_arithmetic_operator_or_prefix() {
        for (query, target, title) in [
            ("1 mi to km", "1.609344", "1.609344 km"),
            ("= 1 mi to km", "1.609344", "1.609344 km"),
            (" 12 inches in ft ", "1", "1 foot"),
            ("2 lb to kg", "0.90718474", "0.90718474 kg"),
            ("1 us-gal to ml", "3785.411784", "3,785.411784 mL"),
            ("32 F to C", "0", "0 °C"),
            ("-40 celsius to fahrenheit", "-40", "-40 °F"),
            ("-273.1500000001 C to K", "-1e-10", "-1e-10 K"),
            (".5 KM TO M", "500", "500 m"),
        ] {
            let result = calculator_entry(query).expect(query);
            assert_eq!(result.kind, EntryKind::Calculator, "{query}");
            assert_eq!(result.target, target, "{query}");
            assert_eq!(result.title, title, "{query}");
        }
        for query in ["1 kg to m", "1 gal to l", "NaN m to km", "inf m to km",
            "1e308 km to mm", "1 m to", "1 mi to km extra"] {
            assert!(calculator_entry(query).is_none(), "{query}");
        }
    }

    #[test]
    fn numeric_percentage_phrases_and_postfix_match_the_reference() {
        for (query, expected) in [
            ("52% of 900", "468"), ("20% off 80", "64"),
            ("15% tip on 80", "92"), ("20% vat in 120", "20"),
            ("15% decrease from 813", "691.05"), ("0% tip on 80", "80"),
            ("-20% vat in 120", "-30"), ("0% vat in 120", "0"),
            ("-20% of 80", "-16"), ("20% off -80", "-64"),
            ("52% OF 900", "468"), ("52 % of 900", "468"),
            ("1e2% of 80", "80"), (".5% of 200", "1"),
            ("20% of 3", "0.6"), ("10% of 3", "0.3"),
            ("10% of 2+3", "0.5"), ("10% of 2*3", "0.6"),
            ("10+5% tip on 80", "94"), ("(10+5)% tip on 80", "92"),
            ("10%2", "0"), ("10 % 3", "1"), ("10 % -3", "-2.9"),
            ("100+10%-2", "108"), ("2+10%3*4", "6"),
            ("200+10%", "220"), ("200-10%", "180"),
            ("200*10%", "20"), ("200/10%", "2,000"),
            ("200+10%*2", "200.2"), ("(200+10%)*2", "440"),
            ("200+10%+10%", "242"), ("200*10%+2", "22"),
            ("10%+2", "2.1"), ("10%-2", "-1.9"),
            ("10%*2", "0.2"), ("10%^2", "0.01"),
            ("-10%*2", "-0.2"), ("(10%)", "10%"),
            ("200+(10%)", "220"), ("$200+10%", "$220.00"),
            ("200+10% of 80", "17,600"), ("2*10% of 60", "12"),
            ("200+10% of 2+3", "1,100"), ("(200+10)% of 80", "168"),
            ("200+10% off 80", "272"), ("200+10% tip on 80", "288"),
            ("200+10% decrease from 80", "272"),
            ("10%+2%", "12%"), ("(10%)*1", "0.1"), ("(10%)+2", "2.1"),
            ("200+10%/2", "210"), ("200+10%*2%", "200.4"),
            ("10%%", "10%"), ("10%", "10%"), ("-10%", "-10%"), ("200+(10%*2)", "200.2"),
            ("200+10% vat in 80", "207.2727272727"),
            ("10%/2", "5%"), ("10%*2%", "0.2%"), ("10%/2%", "5"),
            ("10%-2%", "8%"), ("10%+10%", "20%"),
            ("200-10%/2", "190"), ("200+10%%", "220"),
            ("2*20% off 80", "0.5%"), ("3*10% off 60", "0.5%"),
            ("2*10% off $80", "0.25%"),
            ("2*10% off (30+30)", "0.3333333333%"),
            ("(2*10%) off 60", "0.3333333333%"),
            ("10% off 60*2", "108"), ("2/10% off 60", "33.3333333333%"),
            ("2*10% of 60+2", "12.4"),
        ] {
            for input in [query.to_owned(), format!("= {query}")] {
                let result = calculator_entry(&input).expect(&input);
                assert_eq!(result.kind, EntryKind::Calculator, "{input}");
                assert_eq!(result.title, expected, "{input}");
                assert_eq!(result.target, expected, "{input}");
            }
        }
        let small: f64 = calculator_entry("10% of 1e-10").unwrap().target.parse().unwrap();
        assert!((small - 1e-11).abs() < 1e-25);
        for query in ["10% of", "10% of 200 extra",
            "NaN% of 80", "20% of inf", "1e309% of 80", "200% of 1e308",
            "-100% vat in 120", "15% Discount", "1Password", "2026",
            "2*10% tip on 60", "2*10% vat in 60", "2*10% decrease from 60"] {
            assert!(calculator_entry(query).is_none(), "{query}");
        }
        assert!(calculator_entry(&format!("10% of {}1", " ".repeat(512))).is_none());
    }

    #[test]
    fn monetary_results_reach_search_without_losing_precision_or_rounding_early() {
        for (query, expected) in [
            ("25% off $60", "$45.00"), ("20% vat in €120", "€20.00"),
            ("15% tip on $80 split 3", "$30.67"), ("25% off $60 split 3", "$15.00"),
            ("$0.10 split 3", "$0.03"), ("$1 split 8", "$0.13"),
            ("$-1 split 8", "-$0.13"), ("-$1 split 8", "-$0.13"),
            ("$1.005 split 1", "$1.01"), ("$2.675 split 1", "$2.68"),
            ("0% of $-0.01", "$0.00"), ("20% off -$80", "-$64.00"),
            ("5% tip on $0.10 split 2", "$0.05"), ("25% OFF $1,200", "$900.00"),
            ("25% off 60 USD", "$45.00"), ("25% off (£40 + £20)", "£45.00"),
            ("100 JPY split 3", "¥33"), ("$60 split 2.5", "$24.00"),
            ("$60 split -3", "-$20.00"), ("60 split 3", "20"),
            ("0% off $9007199254740993", "$9,007,199,254,740,993.00"),
            ("10+5% tip on $80", "$94.00"), ("(10+5)% tip on $80", "$92.00"),
            ("$60 split 1+2", "$62.00"), ("$60 split (1+2)", "$20.00"),
            ("25% off $60 split 3+2", "$16.50"), ("$60 split 2*3", "$10.00"),
            ("2+3 split 5", "1"), ("($60 split 2)*3", "$90.00"),
            ("20% off $40*2", "$64.00"), ("15% tip on $80 split 2+1", "$47.15"),
            ("10% of $2 + 3", "$0.50"), ("2 * 10% off $60", "0.3333333333%"),
        ] {
            for input in [query.to_owned(), format!("= {query}")] {
                let entry = calculator_entry(&input).expect(&input);
                assert_eq!(entry.kind, EntryKind::Calculator);
                assert_eq!(entry.title, expected, "{input}");
                assert_eq!(entry.target, expected, "{input}");
            }
        }
        for query in ["$60 split 0", "$60 split", "$60 split 3 extra",
            "$40+€20", "$2*$3", "$2/$3", "$2 split $3", "$20% of 80",
            "$1e9999 split 1", "1Password", "2026"] {
            assert!(calculator_entry(query).is_none(), "{query}");
        }
    }

    #[test]
    fn ratio_percentages_keep_real_division_and_percent_results() {
        for (query, expected) in [
            ("1/8 is what %", "12.5%"), ("1/3 is what %", "33.3333333333%"),
            ("2 is what % of 8", "25%"), ("2/8 as %", "25%"),
            ("-1/8 is what %", "-12.5%"), ("1/-8 is what %", "-12.5%"),
            ("0/8 is what %", "0%"), ("(1+1)/8 is what %", "25%"),
            ("1/(4+4) is what %", "12.5%"), ("1+1/8 is what %", "112.5%"),
            ("1/8 IS WHAT %", "12.5%"), (" 1/8  is  what  % ", "12.5%"),
            ("1/8 is what percent", "12.5%"),
            ("2 as % of 8", "25%"), ("2 / 8 as percent", "25%"),
            ("2^3^2 is what %", "51,200%"), ("-2^2 is what %", "-400%"),
            ("(2^3)^2 is what %", "6,400%"), ("2^(3^2) is what %", "51,200%"),
            ("(9007199254740993-9007199254740992)/8 is what %", "12.5%"),
            ("(10%3)/8 is what %", "12.5%"), ("1e2/8 is what %", "1,250%"),
            ("750 m as % of 3 km", "25%"), ("2 kg as % of 8 kg", "25%"),
            ("-1 K as % of 1 K", "-100%"), ("-274 C as % of 1 C", "-27,400%"),
            ("1 C as % of 1 F", "-5.8064516129%"),
            ("1 F as % of 1 C", "2.9585798817%"),
            ("32 F as % of 100 C", "15.0943396226%"),
            ("1e12 is what %", "100,000,000,000,000%"),
            ("1e-13 is what %", "0%"), ("5e-13 is what %", "0.0000000001%"),
            ("1e28 is what %", "1e30%"),
            ("$2 is what % of $8", "25%"), ("€2 is what % of €8", "25%"),
        ] {
            for input in [query.to_owned(), format!("= {query}")] {
                let result = calculator_entry(&input).expect(&input);
                assert_eq!(result.title, expected, "{input}");
                assert_eq!(result.target, expected, "{input}");
            }
        }
        for query in ["1/0 is what %", "0/0 is what %", "2 is what % of 0",
            "1/(1/0) is what %", "1e309/8 is what %", "1e308*1e308 is what %",
            "1/(10%0) is what %", "(-1)^0.5 is what %", "2^(1/0) is what %",
            "1/8 is what % please", "1/8 is what", "1/8 as", "is what %",
            "(79228162514264337593543950335+1-1)/8 is what %",
            "a=2; a/8 is what %", "1;2 is what %", "true is what %",
            "\"1\" is what %", "math::sqrt(4)/8 is what %",
            "1 kg as % of 8 m", "750 m as % of 0 km", "2 kg as % of inf kg",
            "$2/$8 is what %", "$2 is what % of €8"] {
            assert!(calculator_entry(query).is_none(), "{query}");
        }
        assert!(ratio_percentage(&format!("{}1{} is what %", "(".repeat(40), ")".repeat(40))).is_none());
        assert!(ratio_percentage(&format!("1/8{} is what %", " ".repeat(512))).is_none());
    }

    #[test]
    fn large_catalog_ranks_words_typos_unicode_and_deduplicates_targets() {
        let mut entries = (0..10_000).map(|n| entry(&format!("noise-{n}"), &format!("Project Archive {n}"))).collect::<Vec<_>>();
        let mut code = entry("code", "Visual Studio Code"); code.target = "/Applications/Code.app".into();
        let mut duplicate = code.clone(); duplicate.id = "duplicate".into();
        entries.extend([code, duplicate, entry("decode", "Decode"), entry("fullwidth", "Ｎｏｔｅｓ"), entry("accent", "Café")]);
        let mut index = SearchIndex::default(); index.update(entries);
        for (query, expected) in [("code", "code"), ("studio visual", "code"), ("visaul code", "code"), ("notes", "fullwidth"), ("Cafe\u{301}", "accent")] {
            let result = index.search(query, 64, &HashMap::new(), &HashMap::new());
            assert_eq!(result[0].id, expected, "{query}");
            assert!(!result.iter().any(|e| e.id == "duplicate"));
        }
        assert!(index.search("zzzzzzzz", 10, &HashMap::new(), &HashMap::new()).is_empty());
    }

    #[test]
    fn multi_token_queries_do_not_false_match_shared_prefix_siblings_while_single_token_fuzzy_works() {
        let mut index = SearchIndex::default();
        index.update(vec![
            Entry { id: "xcast:saas-account".into(), title: "SaaS Account".into(), kind: EntryKind::Command, subtitle: "Account, session and sign out".into(), target: String::new() },
            Entry { id: "xcast:saas-teams".into(), title: "SaaS Teams".into(), kind: EntryKind::Command, subtitle: "Teams and members".into(), target: String::new() },
            Entry { id: "xcast:saas-billing".into(), title: "SaaS Billing".into(), kind: EntryKind::Command, subtitle: "Plan, usage and entitlements".into(), target: String::new() },
            Entry { id: "xcast:saas-ai".into(), title: "SaaS AI".into(), kind: EntryKind::Command, subtitle: "Ask team AI".into(), target: String::new() },
            entry("calendar", "Calendar"),
            entry("safari", "Safari"),
        ]);
        let usage = HashMap::new();
        let prefs = HashMap::new();
        for (query, expected) in [
            ("SaaS Account", "xcast:saas-account"),
            ("SaaS Teams", "xcast:saas-teams"),
            ("SaaS Billing", "xcast:saas-billing"),
            ("SaaS AI", "xcast:saas-ai"),
            ("SaaS Accont", "xcast:saas-account"),
        ] {
            let ids: Vec<_> = index.search(query, 10, &usage, &prefs).into_iter().map(|e| e.id).collect();
            assert_eq!(ids, vec![expected], "{query}");
        }
        assert_eq!(index.search("calndr", 10, &usage, &prefs)[0].id, "calendar");
        assert_eq!(index.search("safr", 10, &usage, &prefs)[0].id, "safari");
    }

    #[test]
    fn disabled_entries_are_hidden_from_root_search_and_restored_when_enabled() {
        let mut index = SearchIndex::default();
        index.update(vec![entry("safari", "Safari"), entry("notes", "Notes")]);
        let usage = HashMap::new();
        let disabled_prefs = HashMap::from([(
            "safari".into(),
            LauncherPreference {
                alias: "web".into(),
                hotkey: String::new(),
                disabled: true,
            },
        )]);

        let empty_results: Vec<_> = index
            .search("", 10, &usage, &disabled_prefs)
            .into_iter()
            .map(|e| e.id)
            .collect();
        assert_eq!(empty_results, vec!["notes"]);
        assert!(index.search("safari", 10, &usage, &disabled_prefs).is_empty());
        assert!(index.search("web", 10, &usage, &disabled_prefs).is_empty());

        let enabled_prefs = HashMap::from([(
            "safari".into(),
            LauncherPreference {
                alias: "web".into(),
                hotkey: String::new(),
                disabled: false,
            },
        )]);
        assert_eq!(index.search("web", 10, &usage, &enabled_prefs)[0].id, "safari");
    }

    #[test]
    fn fast_fuzzy_helpers_match_strsim_reference_exactly() {
        let samples = [
            "",
            "a",
            "ab",
            "ba",
            "ca",
            "abc",
            "acb",
            "bac",
            "bca",
            "cab",
            "cba",
            "abcd",
            "acbd",
            "abdc",
            "badc",
            "calndr",
            "calendar",
            "safr",
            "safari",
            "satelite",
            "satellite",
            "v2satelite",
            "v2material",
            "aabbccdd",
            "eeffgghh",
            "material",
            "orchard",
            "project",
            "telescope",
            "telesc",
            "accont",
            "account",
            "visaul",
            "visual",
            "definitely-unmatched-query-99999",
            "orchard project 00000",
            "café",
            "cafe",
        ];
        for &a in &samples {
            for &b in &samples {
                for max_dist in [1usize, 2usize] {
                    let expected = strsim::damerau_levenshtein(a, b) <= max_dist;
                    let actual = damerau_levenshtein_le(a, b, max_dist);
                    assert_eq!(actual, expected, "DL({a:?}, {b:?}, max={max_dist})");
                }
                let expected_jw = strsim::jaro_winkler(a, b);
                let actual_jw = jaro_winkler_fast(a, b);
                assert!(
                    (expected_jw - actual_jw).abs() < 1e-12,
                    "JW({a:?}, {b:?}): expected={expected_jw}, actual={actual_jw}"
                );
            }
        }
    }

    #[test]
    fn alias_cache_and_partial_selection_preserve_ranking_and_dedup() {
        let mut entries = Vec::new();
        for i in 0..40 {
            let mut dup = entry(&format!("dup-{i:02}"), &format!("App Item {i:02}"));
            dup.target = "/Applications/Shared.app".into();
            entries.push(dup);
        }
        for i in 0..40 {
            let mut uniq = entry(&format!("uniq-{i:02}"), &format!("App Unique {i:02}"));
            uniq.target = format!("/Applications/Unique{i:02}.app");
            entries.push(uniq);
        }
        let mut index = SearchIndex::default();
        index.update(entries);
        let usage = HashMap::from([(
            "uniq-35".into(),
            LauncherUsage {
                favorite: true,
                launches: 50,
                last_used: 999,
            },
        )]);
        let prefs = HashMap::from([(
            "uniq-12".into(),
            LauncherPreference {
                alias: "ＷＯＲＫ".into(),
                hotkey: String::new(),
                disabled: false,
            },
        )]);

        // Unicode / fullwidth alias resolves via alias cache across repeated calls.
        assert_eq!(index.search("work", 5, &usage, &prefs)[0].id, "uniq-12");
        assert_eq!(index.search("wor", 5, &usage, &prefs)[0].id, "uniq-12");

        // Partial selection must handle heavy target duplication in the top window cleanly.
        let top10 = index.search("app", 10, &usage, &prefs);
        assert_eq!(top10.len(), 10);
        assert_eq!(top10[0].id, "uniq-35");
        let shared_count = top10
            .iter()
            .filter(|e| e.target == "/Applications/Shared.app")
            .count();
        assert_eq!(shared_count, 1);
    }

    #[test]
    fn calculator_fast_reject_preserves_keywords_colors_and_plain_queries() {
        for query in [
            "epoch",
            "quarter",
            "unix timestamp",
            "red to hex",
            "contrast red blue",
            "mix red and blue",
            "invert red",
            "complement red",
            "red vs blue",
            "molar mass H2O",
            "3周后",
            "=sin(1)",
            "pi+1",
            "pi pi",
            "€50 split 2",
            "USD100",
        ] {
            assert!(calculator_entry(query).is_some(), "expected match for {query}");
        }
        for query in [
            "",
            "safari",
            "weixin",
            "Harbor draft",
            "definitely unmatched query",
            "Visual Studio Code",
            "today",
            "red",
        ] {
            assert!(calculator_entry(query).is_none(), "expected None for {query}");
        }
    }
}
