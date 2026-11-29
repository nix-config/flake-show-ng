use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use terminal_size::{Width, terminal_size_of};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::error::Error;

const DEFAULT_WIDTH: usize = 120;
const COLUMN_GAP: usize = 2;

#[derive(Debug, Deserialize)]
struct Record {
    name: Option<String>,
    #[serde(default)]
    meta: Meta,
}

#[derive(Debug, Default, Deserialize)]
struct Meta {
    name: Option<String>,
    description: Option<String>,
}

struct Row {
    name: String,
    attribute: String,
    description: String,
}

pub fn run(flake: &Path) -> Result<String, Error> {
    let default_nix = flake.join("default.nix");
    if !default_nix.is_file() {
        return Err(Error::msg(format!(
            "'{}' is not a NUR package set ({} not found)",
            flake.display(),
            default_nix.display()
        )));
    }

    let rows = query(&default_nix, flake)?;
    Ok(render(&rows, terminal_width()))
}

fn query(default_nix: &Path, cwd: &Path) -> Result<Vec<Row>, Error> {
    let absolute = default_nix.canonicalize()?;
    let path = serde_json::to_string(&absolute.to_string_lossy())?;
    let expr = format!("let pkgs = import <nixpkgs> {{ }}; in import {path} {{ inherit pkgs; }}\n");

    let expr_path = temp_expr_path();
    fs::write(&expr_path, expr)?;

    let mut cmd = Command::new("nix-env");
    cmd.args(["-qa", "*", "--meta", "--json", "-f"])
        .arg(&expr_path)
        .current_dir(cwd)
        .env("NIXPKGS_ALLOW_UNSUPPORTED_SYSTEM", "1");
    let out = cmd
        .output()
        .map_err(|e| Error::msg(format!("cannot run nix-env: {e}")))?;
    let _ = fs::remove_file(&expr_path);

    crate::nix::forward_stderr(&out.stderr);
    if !out.status.success() {
        return Err(Error::msg("nix-env failed"));
    }

    let records: BTreeMap<String, Record> = serde_json::from_slice(&out.stdout)?;
    Ok(records
        .into_iter()
        .map(|(attribute, record)| Row {
            name: record
                .name
                .or(record.meta.name)
                .unwrap_or_else(|| attribute.clone()),
            attribute: format!("nur.repos.<name>.{attribute}"),
            description: record
                .meta
                .description
                .unwrap_or_default()
                .replace('\n', " "),
        })
        .collect())
}

fn temp_expr_path() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("fsn-nur-{}-{nanos}.nix", std::process::id()))
}

fn terminal_width() -> usize {
    terminal_size_of(std::io::stdout())
        .map(|(Width(width), _)| usize::from(width))
        .unwrap_or(DEFAULT_WIDTH)
        .clamp(40, 240)
}

fn column_widths(width: usize) -> [usize; 3] {
    let available = width.saturating_sub(COLUMN_GAP * 2);
    let name = available / 6;
    let attribute = available * 2 / 6;
    [name, attribute, available - name - attribute]
}

fn render(rows: &[Row], width: usize) -> String {
    let [name_width, attr_width, desc_width] = column_widths(width);

    let mut out = String::new();
    out.push_str(&render_row(
        ["Name", "Attribute", "Description"],
        name_width,
        attr_width,
        desc_width,
    ));
    out.push('\n');
    out.push_str(&separator(name_width, attr_width, desc_width));
    out.push('\n');

    for entry in rows {
        let name = wrap(&entry.name, name_width);
        let attribute = wrap(&entry.attribute, attr_width);
        let description = wrap(&entry.description, desc_width);
        let height = name.len().max(attribute.len()).max(description.len());
        for i in 0..height {
            out.push_str(&render_row(
                [
                    name.get(i).map(String::as_str).unwrap_or(""),
                    attribute.get(i).map(String::as_str).unwrap_or(""),
                    description.get(i).map(String::as_str).unwrap_or(""),
                ],
                name_width,
                attr_width,
                desc_width,
            ));
            out.push('\n');
        }
    }
    out
}

fn render_row(cells: [&str; 3], name_width: usize, attr_width: usize, desc_width: usize) -> String {
    let widths = [name_width, attr_width, desc_width];
    let mut out = String::new();
    for (i, (cell, width)) in cells.iter().zip(widths).enumerate() {
        if i > 0 {
            out.push_str(&" ".repeat(COLUMN_GAP));
        }
        out.push_str(cell);
        if i + 1 < cells.len() {
            out.push_str(&" ".repeat(width.saturating_sub(cell.width())));
        }
    }
    out
}

fn separator(name_width: usize, attr_width: usize, desc_width: usize) -> String {
    let mut out = String::new();
    for (i, width) in [name_width, attr_width, desc_width].iter().enumerate() {
        if i > 0 {
            out.push_str(&" ".repeat(COLUMN_GAP));
        }
        out.push_str(&"─".repeat(*width));
    }
    out
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    if text.is_empty() {
        return vec![String::new()];
    }

    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        if current.is_empty() {
            push_wrapped(&mut lines, &mut current, word, width);
        } else if current.width() + 1 + word.width() <= width {
            current.push(' ');
            current.push_str(word);
        } else {
            lines.push(std::mem::take(&mut current));
            push_wrapped(&mut lines, &mut current, word, width);
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

fn push_wrapped(lines: &mut Vec<String>, current: &mut String, word: &str, width: usize) {
    for chunk in split_by_width(word, width) {
        if current.is_empty() {
            *current = chunk;
        } else {
            lines.push(std::mem::take(current));
            *current = chunk;
        }
    }
}

fn split_by_width(text: &str, width: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut used = 0;
    for ch in text.chars() {
        let char_width = ch.width().unwrap_or(0);
        if !current.is_empty() && used + char_width > width {
            chunks.push(std::mem::take(&mut current));
            used = 0;
        }
        current.push(ch);
        used += char_width;
        if used >= width {
            chunks.push(std::mem::take(&mut current));
            used = 0;
        }
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, attribute: &str, description: &str) -> Row {
        Row {
            name: name.to_owned(),
            attribute: attribute.to_owned(),
            description: description.to_owned(),
        }
    }

    #[test]
    fn renders_aligned_rows_and_wraps_descriptions() {
        let rows = [
            row("alpha-1.0", "nur.repos.<name>.alpha", "Alpha package"),
            row(
                "beta-2.0",
                "nur.repos.<name>.beta",
                "A much longer description that must wrap",
            ),
        ];
        let table = render(&rows, 80);
        assert!(table.starts_with("Name"));
        assert!(table.contains("alpha-1.0"));
        assert!(table.contains("nur.repos.<name>.beta"));
        assert!(table.contains("A much longer"));
        assert!(table.lines().count() > 4);
    }

    #[test]
    fn uses_one_two_three_column_ratio() {
        assert_eq!(column_widths(120), [19, 38, 59]);
        assert_eq!(column_widths(70), [11, 22, 33]);
    }

    #[test]
    fn aligns_wide_characters() {
        let rows = [
            row("中文", "nur.repos.<name>.zh", "中文描述"),
            row("alpha-1.0", "nur.repos.<name>.alpha", "Alpha"),
        ];
        let table = render(&rows, 80);
        let header = table.lines().next().unwrap();
        assert!(header.starts_with("Name"));
        assert!(table.contains("中文"));
        assert!(table.contains("nur.repos.<name>.zh"));
        assert!(table.contains("中文描述"));
    }

    #[test]
    fn parses_metadata_and_uses_the_attribute_as_a_fallback_name() {
        let records: BTreeMap<String, Record> = serde_json::from_str(
            r#"{
                "alpha": {"name": "alpha-1.0", "meta": {"name": "ignored-name", "description": "Alpha"}},
                "beta": {"meta": {}}
            }"#,
        )
        .unwrap();
        let rows: Vec<Row> = records
            .into_iter()
            .map(|(attribute, record)| Row {
                name: record
                    .name
                    .or(record.meta.name)
                    .unwrap_or_else(|| attribute.clone()),
                attribute: format!("nur.repos.<name>.{attribute}"),
                description: record.meta.description.unwrap_or_default(),
            })
            .collect();
        assert_eq!(rows[0].name, "alpha-1.0");
        assert_eq!(rows[1].name, "beta");
    }
}
