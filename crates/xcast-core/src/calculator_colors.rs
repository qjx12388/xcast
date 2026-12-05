//! Offline CSS color parser and converter (`#RGB`, `#RRGGBB`, `#RRGGBBAA`, `rgb()`, `hsl()`).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ColorFormat {
    Hex,
    Rgb,
    Hsl,
}

#[derive(Clone, Copy, Debug)]
struct ColorValue {
    r: u8,
    g: u8,
    b: u8,
    /// Optional alpha in `0.0..=1.0` when supplied with alpha < 1.0 or explicit `rgba`/`hsla`/`#RRGGBBAA`.
    alpha: Option<f64>,
    source: ColorFormat,
}

pub(crate) fn calculate(query: &str) -> Option<String> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return None;
    }

    let (source_str, explicit_target) = split_target(trimmed);
    let parsed = parse_color(source_str.trim())?;
    let target = explicit_target.unwrap_or(match parsed.source {
        ColorFormat::Hex => ColorFormat::Rgb,
        ColorFormat::Rgb | ColorFormat::Hsl => ColorFormat::Hex,
    });
    Some(format_color(parsed, target))
}

fn split_target(input: &str) -> (&str, Option<ColorFormat>) {
    let lower = input.to_ascii_lowercase();
    for sep in [" to ", " in ", " as "] {
        if let Some(pos) = lower.rfind(sep) {
            let lhs = input[..pos].trim();
            let rhs = lower[pos + sep.len()..].trim();
            let fmt = match rhs {
                "hex" => Some(ColorFormat::Hex),
                "rgb" | "rgba" => Some(ColorFormat::Rgb),
                "hsl" | "hsla" => Some(ColorFormat::Hsl),
                _ => None,
            };
            if fmt.is_some() && !lhs.is_empty() {
                return (lhs, fmt);
            }
        }
    }
    (input, None)
}

fn parse_color(input: &str) -> Option<ColorValue> {
    if let Some(hex) = input.strip_prefix('#') {
        return parse_hex(hex);
    }
    let lower = input.to_ascii_lowercase();
    if let Some(inner) = strip_call(&lower, "rgb") {
        return parse_rgb_inner(inner, false);
    }
    if let Some(inner) = strip_call(&lower, "rgba") {
        return parse_rgb_inner(inner, true);
    }
    if let Some(inner) = strip_call(&lower, "hsl") {
        return parse_hsl_inner(inner, false);
    }
    if let Some(inner) = strip_call(&lower, "hsla") {
        return parse_hsl_inner(inner, true);
    }
    None
}

fn strip_call<'a>(lower: &'a str, name: &str) -> Option<&'a str> {
    let rest = lower.strip_prefix(name)?.trim_start();
    rest.strip_prefix('(')?.strip_suffix(')').map(str::trim)
}

fn parse_hex(hex: &str) -> Option<ColorValue> {
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        3 => {
            let b = hex.as_bytes();
            let r = u8::from_str_radix(&String::from_utf8_lossy(&[b[0], b[0]]), 16).ok()?;
            let g = u8::from_str_radix(&String::from_utf8_lossy(&[b[1], b[1]]), 16).ok()?;
            let bl = u8::from_str_radix(&String::from_utf8_lossy(&[b[2], b[2]]), 16).ok()?;
            Some(ColorValue { r, g, b: bl, alpha: None, source: ColorFormat::Hex })
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some(ColorValue { r, g, b, alpha: None, source: ColorFormat::Hex })
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some(ColorValue {
                r,
                g,
                b,
                alpha: (a < 255).then(|| f64::from(a) / 255.0),
                source: ColorFormat::Hex,
            })
        }
        _ => None,
    }
}

fn split_channels_and_alpha(inner: &str) -> Option<(Vec<&str>, Option<&str>)> {
    let (head, slash_alpha) = if let Some((left, right)) = inner.split_once('/') {
        (left.trim(), Some(right.trim()))
    } else {
        (inner.trim(), None)
    };
    let parts: Vec<&str> = if head.contains(',') {
        head.split(',').map(str::trim).collect()
    } else {
        head.split_whitespace().collect()
    };
    if slash_alpha.is_some() {
        (parts.len() == 3).then_some((parts, slash_alpha))
    } else if parts.len() == 4 {
        Some((parts[..3].to_vec(), Some(parts[3])))
    } else if parts.len() == 3 {
        Some((parts, None))
    } else {
        None
    }
}

fn parse_rgb_channel(raw: &str) -> Option<u8> {
    if let Some(pct_str) = raw.strip_suffix('%') {
        let pct: f64 = pct_str.trim().parse().ok()?;
        if !pct.is_finite() || !(0.0..=100.0).contains(&pct) {
            return None;
        }
        return Some((pct * 2.55).round().clamp(0.0, 255.0) as u8);
    }
    let val: f64 = raw.parse().ok()?;
    if !val.is_finite() || !(0.0..=255.0).contains(&val) {
        return None;
    }
    Some(val.round().clamp(0.0, 255.0) as u8)
}

fn parse_alpha(raw: &str) -> Option<f64> {
    let val = if let Some(pct_str) = raw.strip_suffix('%') {
        pct_str.trim().parse::<f64>().ok()? / 100.0
    } else {
        raw.parse::<f64>().ok()?
    };
    (val.is_finite() && (0.0..=1.0).contains(&val)).then_some(val)
}

fn parse_rgb_inner(inner: &str, expect_rgba: bool) -> Option<ColorValue> {
    let (channels, alpha_str) = split_channels_and_alpha(inner)?;
    if expect_rgba && alpha_str.is_none() {
        return None;
    }
    let r = parse_rgb_channel(channels[0])?;
    let g = parse_rgb_channel(channels[1])?;
    let b = parse_rgb_channel(channels[2])?;
    let alpha = match alpha_str {
        Some(raw) => {
            let a = parse_alpha(raw)?;
            (a < 0.9999).then_some(a)
        }
        None => None,
    };
    Some(ColorValue { r, g, b, alpha, source: ColorFormat::Rgb })
}

fn parse_hsl_inner(inner: &str, expect_hsla: bool) -> Option<ColorValue> {
    let (channels, alpha_str) = split_channels_and_alpha(inner)?;
    if expect_hsla && alpha_str.is_none() {
        return None;
    }
    let h_raw = channels[0].strip_suffix("deg").unwrap_or(channels[0]).trim();
    let h: f64 = h_raw.parse().ok()?;
    if !h.is_finite() || !(-360.0..=360.0).contains(&h) {
        return None;
    }
    let s_raw = channels[1].strip_suffix('%').unwrap_or(channels[1]).trim();
    let l_raw = channels[2].strip_suffix('%').unwrap_or(channels[2]).trim();
    let s: f64 = s_raw.parse().ok()?;
    let l: f64 = l_raw.parse().ok()?;
    if !s.is_finite() || !l.is_finite() || !(0.0..=100.0).contains(&s) || !(0.0..=100.0).contains(&l) {
        return None;
    }
    let alpha = match alpha_str {
        Some(raw) => {
            let a = parse_alpha(raw)?;
            (a < 0.9999).then_some(a)
        }
        None => None,
    };
    let (r, g, b) = hsl_to_rgb(h, s, l);
    Some(ColorValue { r, g, b, alpha, source: ColorFormat::Hsl })
}

fn hsl_to_rgb(h_deg: f64, s_pct: f64, l_pct: f64) -> (u8, u8, u8) {
    let h = h_deg.rem_euclid(360.0);
    let s = s_pct / 100.0;
    let l = l_pct / 100.0;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let h_prime = h / 60.0;
    let x = c * (1.0 - (h_prime % 2.0 - 1.0).abs());
    let (r1, g1, b1) = if h_prime < 1.0 {
        (c, x, 0.0)
    } else if h_prime < 2.0 {
        (x, c, 0.0)
    } else if h_prime < 3.0 {
        (0.0, c, x)
    } else if h_prime < 4.0 {
        (0.0, x, c)
    } else if h_prime < 5.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    let m = l - c / 2.0;
    (
        ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (u32, u32, u32) {
    let rf = f64::from(r) / 255.0;
    let gf = f64::from(g) / 255.0;
    let bf = f64::from(b) / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let d = max - min;
    let l = (max + min) / 2.0;
    if d == 0.0 {
        return (0, 0, (l * 100.0).round() as u32);
    }
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = 60.0
        * if (rf - max).abs() < f64::EPSILON {
            (gf - bf) / d + if gf < bf { 6.0 } else { 0.0 }
        } else if (gf - max).abs() < f64::EPSILON {
            (bf - rf) / d + 2.0
        } else {
            (rf - gf) / d + 4.0
        };
    (
        (h.round().rem_euclid(360.0)) as u32,
        (s * 100.0).round().clamp(0.0, 100.0) as u32,
        (l * 100.0).round().clamp(0.0, 100.0) as u32,
    )
}

fn format_alpha(a: f64) -> String {
    let formatted = format!("{a:.2}");
    formatted
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}

fn format_color(color: ColorValue, target: ColorFormat) -> String {
    match target {
        ColorFormat::Hex => match color.alpha {
            Some(a) => {
                let a_u8 = (a * 255.0).round().clamp(0.0, 255.0) as u8;
                format!("#{:02x}{:02x}{:02x}{:02x}", color.r, color.g, color.b, a_u8)
            }
            None => format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b),
        },
        ColorFormat::Rgb => match color.alpha {
            Some(a) => format!("rgba({}, {}, {}, {})", color.r, color.g, color.b, format_alpha(a)),
            None => format!("rgb({}, {}, {})", color.r, color.g, color.b),
        },
        ColorFormat::Hsl => {
            let (h, s, l) = rgb_to_hsl(color.r, color.g, color.b);
            match color.alpha {
                Some(a) => format!("hsla({h}, {s}%, {l}%, {})", format_alpha(a)),
                None => format!("hsl({h}, {s}%, {l}%)"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_between_hex_rgb_and_hsl() {
        assert_eq!(calculate("#ff5733").as_deref(), Some("rgb(255, 87, 51)"));
        assert_eq!(calculate("#f53").as_deref(), Some("rgb(255, 85, 51)"));
        assert_eq!(calculate("#FF5733 to hsl").as_deref(), Some("hsl(11, 100%, 60%)"));
        assert_eq!(calculate("#f53 as hex").as_deref(), Some("#ff5533"));
        assert_eq!(calculate("rgb(255, 87, 51)").as_deref(), Some("#ff5733"));
        assert_eq!(calculate("rgb(255 87 51) in hsl").as_deref(), Some("hsl(11, 100%, 60%)"));
        assert_eq!(calculate("hsl(11, 100%, 60%)").as_deref(), Some("#ff5833"));
        assert_eq!(calculate("hsl(11deg, 100%, 60%) to rgb").as_deref(), Some("rgb(255, 88, 51)"));
        assert_eq!(calculate("hsl(0, 100%, 50%)").as_deref(), Some("#ff0000"));
        assert_eq!(calculate("rgba(255, 87, 51, 0.5) to hex").as_deref(), Some("#ff573380"));
        assert_eq!(calculate("#ff573380 to rgb").as_deref(), Some("rgba(255, 87, 51, 0.5)"));
        assert_eq!(crate::calculator_entry("#ff5733").unwrap().target, "rgb(255, 87, 51)");
        assert_eq!(crate::calculator_entry("= rgb(255, 87, 51) to hsl").unwrap().target, "hsl(11, 100%, 60%)");
        assert_eq!(crate::calculator_entry("hsl(0, 100%, 50%)").unwrap().target, "#ff0000");
    }

    #[test]
    fn rejects_invalid_colors_and_unrelated_queries() {
        for bad in [
            "#1234",
            "#12345",
            "#zzzzzz",
            "#ff5733 + 1",
            "rgb(300, 0, 0)",
            "rgba(0, 0, 0, 1.5)",
            "rgb(10, 20)",
            "hsl(0, 120%, 50%)",
            "1Password",
            "ff5733",
        ] {
            assert_eq!(calculate(bad), None, "{bad}");
        }
    }
}
