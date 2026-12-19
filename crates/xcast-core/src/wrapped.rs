//! Local-only, account-free Wrapped 2026 summary and deterministic wallpaper exports.
use crate::LauncherUsage;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WrappedCommandStat {
    pub id: String,
    pub title: String,
    pub launches: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WrappedCounts {
    pub notes: usize,
    pub calculations: usize,
    pub snippets: usize,
    pub quicklinks: usize,
    pub ai_chats: usize,
    pub ai_messages: usize,
    pub dictations: usize,
    pub translations: usize,
    pub clipboard_items: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WrappedSummary {
    pub year: u16,
    pub total_launches: u64,
    pub unique_commands_used: usize,
    pub favorites_count: usize,
    pub top_commands: Vec<WrappedCommandStat>,
    pub counts: WrappedCounts,
}

pub fn compute_wrapped_summary(
    year: u16,
    usage: &HashMap<String, LauncherUsage>,
    titles: &HashMap<String, String>,
    counts: WrappedCounts,
) -> WrappedSummary {
    let mut total_launches: u64 = 0;
    let mut unique_commands_used: usize = 0;
    let mut favorites_count: usize = 0;
    let mut stats = Vec::new();

    for (id, entry) in usage {
        if entry.favorite {
            favorites_count += 1;
        }
        let launches = entry.launches as u64;
        if launches > 0 {
            total_launches = total_launches.saturating_add(launches);
            unique_commands_used += 1;
            let title = titles
                .get(id)
                .map(|t| t.trim())
                .filter(|t| !t.is_empty())
                .unwrap_or(id.as_str())
                .to_owned();
            stats.push(WrappedCommandStat {
                id: id.clone(),
                title,
                launches,
            });
        }
    }

    stats.sort_by(|a, b| {
        b.launches
            .cmp(&a.launches)
            .then_with(|| a.title.cmp(&b.title))
            .then_with(|| a.id.cmp(&b.id))
    });
    stats.truncate(5);

    WrappedSummary {
        year,
        total_launches,
        unique_commands_used,
        favorites_count,
        top_commands: stats,
        counts,
    }
}

pub fn render_wrapped_markdown(summary: &WrappedSummary) -> String {
    let mut out = format!(
        "# XCast Wrapped {}\n\nGenerated 100% locally on this Mac without an account. No secret values or clipboard contents are included.\n\n## Highlights\n\n- **Total launches:** {}\n- **Unique commands used:** {}\n- **Favorites pinned:** {}\n",
        summary.year,
        summary.total_launches,
        summary.unique_commands_used,
        summary.favorites_count
    );

    out.push_str("\n## Top Commands\n\n");
    if summary.top_commands.is_empty() {
        out.push_str("_No command launches recorded yet._\n");
    } else {
        out.push_str("| Rank | Command | Launches |\n| --- | --- | --- |\n");
        for (idx, cmd) in summary.top_commands.iter().enumerate() {
            let safe_title = cmd.title.replace('|', "\\|").replace('\n', " ");
            out.push_str(&format!("| {} | {} | {} |\n", idx + 1, safe_title, cmd.launches));
        }
    }

    let c = &summary.counts;
    out.push_str(&format!(
        "\n## Local Productivity Totals\n\n| Category | Count |\n| --- | --- |\n| Notes | {} |\n| Calculations | {} |\n| Snippets | {} |\n| Quicklinks | {} |\n| AI Chats | {} |\n| AI Messages | {} |\n| Dictations | {} |\n| Translations | {} |\n| Clipboard Items Stored | {} |\n",
        c.notes,
        c.calculations,
        c.snippets,
        c.quicklinks,
        c.ai_chats,
        c.ai_messages,
        c.dictations,
        c.translations,
        c.clipboard_items
    ));
    out
}

fn xml_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_control() {
            continue;
        }
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

pub fn render_wrapped_wallpaper_svg(summary: &WrappedSummary) -> String {
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1920\" height=\"1080\" viewBox=\"0 0 1920 1080\">\
<defs>\
<linearGradient id=\"bg\" x1=\"0\" y1=\"0\" x2=\"1\" y2=\"1\">\
<stop offset=\"0%\" stop-color=\"#0b1020\"/>\
<stop offset=\"50%\" stop-color=\"#1a153a\"/>\
<stop offset=\"100%\" stop-color=\"#0f2744\"/>\
</linearGradient>\
<linearGradient id=\"bar\" x1=\"0\" y1=\"0\" x2=\"1\" y2=\"0\">\
<stop offset=\"0%\" stop-color=\"#38bdf8\"/>\
<stop offset=\"100%\" stop-color=\"#a78bfa\"/>\
</linearGradient>\
</defs>\
<rect width=\"1920\" height=\"1080\" fill=\"url(#bg)\"/>\
<circle cx=\"1580\" cy=\"220\" r=\"280\" fill=\"#6366f1\" fill-opacity=\"0.14\"/>\
<circle cx=\"340\" cy=\"880\" r=\"320\" fill=\"#0ea5e9\" fill-opacity=\"0.12\"/>\
<text x=\"120\" y=\"170\" fill=\"#f8fafc\" font-family=\"-apple-system, BlinkMacSystemFont, sans-serif\" font-size=\"76\" font-weight=\"700\">XCast Wrapped {}</text>\
<text x=\"120\" y=\"222\" fill=\"#94a3b8\" font-family=\"-apple-system, BlinkMacSystemFont, sans-serif\" font-size=\"26\">100% local · account-free summary</text>",
        summary.year
    );

    let cards = [
        ("TOTAL LAUNCHES", summary.total_launches.to_string()),
        ("COMMANDS USED", summary.unique_commands_used.to_string()),
        ("NOTES", summary.counts.notes.to_string()),
        ("CALCULATIONS", summary.counts.calculations.to_string()),
    ];
    for (idx, (label, value)) in cards.iter().enumerate() {
        let x = 120 + idx * 430;
        svg.push_str(&format!(
            "<rect x=\"{x}\" y=\"290\" width=\"390\" height=\"160\" rx=\"20\" fill=\"#ffffff\" fill-opacity=\"0.07\" stroke=\"#ffffff\" stroke-opacity=\"0.12\"/>\
<text x=\"{}\" y=\"345\" fill=\"#94a3b8\" font-family=\"-apple-system, BlinkMacSystemFont, sans-serif\" font-size=\"20\" font-weight=\"600\">{}</text>\
<text x=\"{}\" y=\"416\" fill=\"#f8fafc\" font-family=\"-apple-system, BlinkMacSystemFont, sans-serif\" font-size=\"54\" font-weight=\"700\">{}</text>",
            x + 32,
            xml_escape(label),
            x + 32,
            xml_escape(value)
        ));
    }

    svg.push_str(
        "<text x=\"120\" y=\"545\" fill=\"#cbd5e1\" font-family=\"-apple-system, BlinkMacSystemFont, sans-serif\" font-size=\"30\" font-weight=\"600\">Top Commands</text>",
    );
    let max_launches = summary
        .top_commands
        .first()
        .map_or(1, |c| c.launches.max(1));
    for (idx, cmd) in summary.top_commands.iter().enumerate() {
        let y = 590 + idx * 80;
        let bar_w = ((cmd.launches as f64 / max_launches as f64) * 980.0).round() as usize;
        let short_title: String = cmd.title.chars().take(48).collect();
        svg.push_str(&format!(
            "<text x=\"120\" y=\"{}\" fill=\"#f8fafc\" font-family=\"-apple-system, BlinkMacSystemFont, sans-serif\" font-size=\"26\">{}. {}</text>\
<rect x=\"700\" y=\"{}\" width=\"980\" height=\"32\" rx=\"16\" fill=\"#ffffff\" fill-opacity=\"0.08\"/>\
<rect x=\"700\" y=\"{}\" width=\"{}\" height=\"32\" rx=\"16\" fill=\"url(#bar)\"/>\
<text x=\"1705\" y=\"{}\" fill=\"#cbd5e1\" font-family=\"-apple-system, BlinkMacSystemFont, sans-serif\" font-size=\"24\" font-weight=\"600\">{}</text>",
            y + 26,
            idx + 1,
            xml_escape(&short_title),
            y + 4,
            y + 4,
            bar_w.max(24),
            y + 28,
            cmd.launches
        ));
    }

    svg.push_str("</svg>");
    svg
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &b in bytes {
        s1 = (s1 + u32::from(b)) % 65_521;
        s2 = (s2 + s1) % 65_521;
    }
    (s2 << 16) | s1
}

fn push_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut hasher_input = Vec::with_capacity(4 + data.len());
    hasher_input.extend_from_slice(kind);
    hasher_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&hasher_input).to_be_bytes());
}

fn zlib_stored(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len() + (raw.len() / 65_535 + 1) * 5 + 6);
    out.extend_from_slice(&[0x78, 0x01]);
    let chunks = raw.chunks(65_535).collect::<Vec<_>>();
    if chunks.is_empty() {
        out.push(0x01);
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(!0u16).to_le_bytes());
    } else {
        for (idx, chunk) in chunks.iter().enumerate() {
            let is_last = u8::from(idx + 1 == chunks.len());
            let len = chunk.len() as u16;
            out.push(is_last);
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&(!len).to_le_bytes());
            out.extend_from_slice(chunk);
        }
    }
    out.extend_from_slice(&adler32(raw).to_be_bytes());
    out
}

/// Pure-Rust deterministic 640x360 PNG wallpaper encoding gradient + top-command bars.
pub fn render_wrapped_wallpaper_png(summary: &WrappedSummary) -> Vec<u8> {
    const W: usize = 640;
    const H: usize = 360;
    let stride = 1 + W * 4;
    let mut raw = vec![0u8; stride * H];
    let max_launches = summary
        .top_commands
        .first()
        .map_or(1, |c| c.launches.max(1));

    let bar_widths: Vec<usize> = summary
        .top_commands
        .iter()
        .take(5)
        .map(|cmd| ((cmd.launches as f64 / max_launches as f64) * 420.0).round() as usize)
        .collect();

    for y in 0..H {
        let row_start = y * stride;
        raw[row_start] = 0; // filter: None
        let ty = y as f32 / (H - 1) as f32;
        for x in 0..W {
            let tx = x as f32 / (W - 1) as f32;
            let mut r = (11.0 + tx * 24.0 + ty * 12.0).clamp(0.0, 255.0) as u8;
            let mut g = (16.0 + tx * 14.0 + ty * 26.0).clamp(0.0, 255.0) as u8;
            let mut b = (36.0 + tx * 48.0 + ty * 40.0).clamp(0.0, 255.0) as u8;

            // Subtle accent card frame
            if (40..600).contains(&x) && (40..108).contains(&y) {
                r = r.saturating_add(14);
                g = g.saturating_add(16);
                b = b.saturating_add(24);
            }

            // Up to 5 top-command proportion bars
            for (idx, bw) in bar_widths.iter().enumerate() {
                let by0 = 148 + idx * 34;
                let by1 = by0 + 18;
                if (by0..by1).contains(&y) && (110..530).contains(&x) {
                    if x < 110 + (*bw).max(8) {
                        let t = (x - 110) as f32 / 420.0;
                        r = (56.0 + t * 111.0) as u8;
                        g = (189.0 - t * 50.0) as u8;
                        b = (248.0 + t * 2.0).min(255.0) as u8;
                    } else {
                        r = r.saturating_add(16);
                        g = g.saturating_add(18);
                        b = b.saturating_add(24);
                    }
                }
            }

            let px = row_start + 1 + x * 4;
            raw[px] = r;
            raw[px + 1] = g;
            raw[px + 2] = b;
            raw[px + 3] = 255;
        }
    }

    let mut png = Vec::with_capacity(16 * 1024);
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(W as u32).to_be_bytes());
    ihdr.extend_from_slice(&(H as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
    push_png_chunk(&mut png, b"IHDR", &ihdr);
    push_png_chunk(&mut png, b"IDAT", &zlib_stored(&raw));
    push_png_chunk(&mut png, b"IEND", &[]);
    png
}

pub fn export_wrapped_file(path: &Path, bytes: &[u8]) -> Result<PathBuf> {
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        ensure!(
            !meta.file_type().is_symlink() && meta.is_file(),
            "Refusing to overwrite symlink or non-regular file"
        );
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).context("Failed to create export directory")?;
    }
    let tmp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let write_res = (|| -> Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    })();
    if write_res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    write_res?;
    Ok(path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_summary() -> WrappedSummary {
        let mut usage = HashMap::new();
        usage.insert(
            "cmd:a".into(),
            LauncherUsage {
                favorite: true,
                launches: 10,
                last_used: 100,
            },
        );
        usage.insert(
            "cmd:b".into(),
            LauncherUsage {
                favorite: false,
                launches: 10,
                last_used: 90,
            },
        );
        usage.insert(
            "cmd:c".into(),
            LauncherUsage {
                favorite: false,
                launches: 25,
                last_used: 200,
            },
        );
        usage.insert(
            "cmd:zero".into(),
            LauncherUsage {
                favorite: true,
                launches: 0,
                last_used: 0,
            },
        );
        let mut titles = HashMap::new();
        titles.insert("cmd:a".into(), "Alpha & <Beta>".into());
        titles.insert("cmd:b".into(), "Bravo".into());
        titles.insert("cmd:c".into(), "Charlie".into());
        compute_wrapped_summary(
            2026,
            &usage,
            &titles,
            WrappedCounts {
                notes: 7,
                calculations: 42,
                snippets: 5,
                quicklinks: 9,
                ai_chats: 3,
                ai_messages: 18,
                dictations: 4,
                translations: 6,
                clipboard_items: 120,
            },
        )
    }

    #[test]
    fn summary_orders_deterministically_and_markdown_svg_escape_xml() {
        let summary = sample_summary();
        assert_eq!(summary.total_launches, 45);
        assert_eq!(summary.unique_commands_used, 3);
        assert_eq!(summary.favorites_count, 2);
        assert_eq!(summary.top_commands[0].id, "cmd:c");
        assert_eq!(summary.top_commands[1].id, "cmd:a");
        assert_eq!(summary.top_commands[2].id, "cmd:b");

        let md = render_wrapped_markdown(&summary);
        assert!(md.contains("# XCast Wrapped 2026"));
        assert!(md.contains("Alpha & <Beta>"));
        assert!(md.contains("| Calculations | 42 |"));

        let svg = render_wrapped_wallpaper_svg(&summary);
        assert!(svg.starts_with("<svg "));
        assert!(svg.contains("Alpha &amp; &lt;Beta&gt;"));
        assert!(!svg.contains("Alpha & <Beta>"));
    }

    #[test]
    fn png_has_valid_signature_and_chunks_and_export_rejects_symlinks() {
        let summary = sample_summary();
        let png = render_wrapped_wallpaper_png(&summary);
        assert_eq!(&png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        assert_eq!(&png[12..16], b"IHDR");
        assert!(png.windows(4).any(|w| w == b"IDAT"));
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");

        let dir = tempfile::tempdir().unwrap();
        let out_path = dir.path().join("wrapped.png");
        export_wrapped_file(&out_path, &png).unwrap();
        assert_eq!(std::fs::read(&out_path).unwrap(), png);

        #[cfg(unix)]
        {
            let link_path = dir.path().join("link.png");
            std::os::unix::fs::symlink(&out_path, &link_path).unwrap();
            assert!(export_wrapped_file(&link_path, b"overwrite").is_err());
        }
    }
}
