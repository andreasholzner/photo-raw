//! Lens correction ("Objektivkorrektur") in every edit the tool makes (US-3).
//!
//! A lens that reports itself gets darktable's lens correction from the correction data the
//! camera embeds in the raw, as darktable sets it when the module is switched on; a lens that
//! doesn't (the manual Samyang 12 mm) gets the owner's preset for it.

use crate::history_edit::{Entry, parse, write};
use crate::sidecar;
use anyhow::{Context, Result};
use std::path::Path;

/// darktable's lens correction from the embedded correction data.
const EMBEDDED: &str = include_str!("../data/lens.xmp");
/// The owner's lens preset for photos whose lens doesn't report itself.
pub const PRESET: &str = "12mm, f/2.0";

/// The lens model the raw's EXIF names; `None` for a lens that doesn't report itself (a manual
/// lens shows as "----").
pub fn lens_model(raw: &Path) -> Result<Option<String>> {
    let file =
        std::fs::File::open(raw).with_context(|| format!("cannot open {}", raw.display()))?;
    let exif = exif::Reader::new()
        .read_from_container(&mut std::io::BufReader::new(file))
        .with_context(|| format!("cannot read EXIF of {}", raw.display()))?;
    let model = exif
        .get_field(exif::Tag::LensModel, exif::In::PRIMARY)
        .and_then(|f| match &f.value {
            exif::Value::Ascii(v) => v
                .first()
                .map(|b| String::from_utf8_lossy(b).trim().to_string()),
            _ => None,
        });
    Ok(model.filter(|m| !m.is_empty() && m.chars().any(|c| c.is_ascii_alphanumeric())))
}

/// The history entry for darktable's lens correction from the embedded correction data.
pub fn embedded() -> Result<Entry> {
    parse(EMBEDDED)?
        .entries
        .into_iter()
        .next()
        .context("no lens entry in data/lens.xmp")
}

/// The history entry for the lens preset `name` in darktable's presets (data.db in
/// `darktable_config`).
pub fn preset(darktable_config: &Path, name: &str) -> Result<Entry> {
    let data = darktable_config.join("data.db");
    let read = |db: &Path| -> rusqlite::Result<(i64, Vec<u8>, Vec<u8>, i64)> {
        let c = rusqlite::Connection::open_with_flags(
            format!("file:{}?mode=ro", db.display()),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
        )?;
        c.busy_timeout(std::time::Duration::from_secs(2))?;
        c.query_row(
            "SELECT op_version, op_params, blendop_params, blendop_version FROM presets
             WHERE operation = 'lens' AND name = ?1",
            [name],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
    };
    let (version, params, blend, blend_version) = match read(&data) {
        Ok(row) => row,
        // darktable holds data.db locked while it runs: read a copy
        Err(e) if crate::status::is_locked(&e) => {
            let dir = std::env::temp_dir().join(format!("photoflow-lens-{}", std::process::id()));
            std::fs::create_dir_all(&dir)?;
            let copy = dir.join("data.db");
            std::fs::copy(&data, &copy)?;
            let row = read(&copy);
            let _ = std::fs::remove_dir_all(&dir);
            row.with_context(|| format!("no lens preset \"{name}\" in darktable's presets"))?
        }
        Err(e) => {
            return Err(e).with_context(|| {
                format!(
                    "no lens preset \"{name}\" in darktable's presets ({})",
                    data.display()
                )
            });
        }
    };
    let mut e = embedded()?;
    e.set("modversion", version.to_string());
    e.set("params", sidecar::encode(&params));
    e.set("blendop_version", blend_version.to_string());
    e.set("blendop_params", sidecar::encode(&blend));
    Ok(e)
}

/// Whether a history corrects the lens.
pub fn corrected(history: &sidecar::History) -> bool {
    history.steps.iter().any(|s| s.operation == "lens")
}

/// The sidecar text with `lens` as the lens correction: appended, unless the history's lens
/// correction is already this one.
pub fn with_lens(sidecar_text: &str, lens: &Entry) -> Result<String> {
    let p = parse(sidecar_text)?;
    let blob = |e: &Entry, k: &str| sidecar::decode(e.get(k)).ok();
    let same = |a: &Entry| -> bool {
        ["modversion", "blendop_version"]
            .iter()
            .all(|k| a.get(k) == lens.get(k))
            && ["params", "blendop_params"]
                .iter()
                .all(|k| blob(a, k).is_some() && blob(a, k) == blob(lens, k))
    };
    let active = crate::history_edit::active(&p.entries);
    if active
        .iter()
        .any(|e| e.get("operation") == "lens" && e.prio() == 0 && same(e))
    {
        return Ok(sidecar_text.to_string());
    }
    let mut entries = p.entries.clone();
    let mut e = lens.clone();
    e.set("num", entries.len().to_string());
    e.set("multi_priority", "0".into());
    e.set("enabled", "1".into());
    entries.push(e);
    let mut attrs = vec![
        ("xmp_version", "5".to_string()),
        ("auto_presets_applied", "1".to_string()),
        ("history_end", entries.len().to_string()),
    ];
    if !p.order_version.is_empty() {
        attrs.push(("iop_order_version", p.order_version.clone()));
    }
    if let Some(l) = &p.order_list {
        attrs.push(("iop_order_list", l.clone()));
    }
    Ok(write(&attrs, &entries, &p.masks))
}

#[cfg(test)]
mod tests {
    use super::*;

    const IMPORT: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description xmlns:darktable="http://darktable.sf.net/" darktable:history_end="1" darktable:iop_order_version="4">
<darktable:history><rdf:Seq>
<rdf:li darktable:num="0" darktable:operation="exposure" darktable:enabled="1" darktable:modversion="7" darktable:params="00" darktable:multi_name="" darktable:multi_priority="0" darktable:blendop_version="14" darktable:blendop_params="00"/>
</rdf:Seq></darktable:history></rdf:Description></rdf:RDF></x:xmpmeta>"#;

    #[test]
    fn the_lens_correction_is_appended_once() {
        let lens = embedded().unwrap();
        let once = with_lens(IMPORT, &lens).unwrap();
        let h = sidecar::parse(&once).unwrap();
        assert!(corrected(&h));
        assert_eq!(h.steps.len(), 2);
        assert_eq!(with_lens(&once, &lens).unwrap(), once);
    }
}
