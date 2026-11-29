//! The print export preset per photo (US-16): edits that sharpen keep the old preset, the others
//! get the one whose style brings the print sharpening (US-5).
//!
//! Called by photoflow's darktable script as `photoflow export-presets <handover> <plan>`: the
//! hand-over file lists one sidecar per line, darktable having just written it; the plan file
//! gets one line per sidecar, `<sidecar>\t<preset>`.

use crate::sidecar::{self, History};
use anyhow::{Context, Result};
use std::path::Path;

/// For edits that already sharpen: the owner's print preset, with "Aufhellung Druck".
pub const OLD_PRESET: &str = "Fotobuch";
/// For edits without sharpening: the same preset with the style "photoflow Druck v1".
pub const NEW_PRESET: &str = "Fotobuch (neu)";

/// Modules that sharpen: the owner's sharpen presets, and highpass "schärfen" (night edits).
const SHARPENING: &[&str] = &["sharpen", "highpass"];

/// Whether the edit sharpens: a sharpening module is switched on in its active history.
pub fn sharpens(history: &History) -> bool {
    history
        .steps
        .iter()
        .any(|s| SHARPENING.contains(&s.operation.as_str()))
}

/// The print export preset for an edit.
pub fn preset(history: &History) -> &'static str {
    if sharpens(history) {
        OLD_PRESET
    } else {
        NEW_PRESET
    }
}

/// Writes the preset of each sidecar listed in `handover` to `plan`. A sidecar that can't be
/// read stops the run: exporting it with a guessed preset could sharpen it twice.
pub fn run(handover: &Path, plan: &Path) -> Result<()> {
    let text = std::fs::read_to_string(handover)
        .with_context(|| format!("cannot read {}", handover.display()))?;
    let mut out = String::new();
    for line in text.lines().filter(|l| !l.is_empty()) {
        let history = sidecar::read(Path::new(line))?;
        out.push_str(&format!("{line}\t{}\n", preset(&history)));
    }
    std::fs::write(plan, out).with_context(|| format!("cannot write {}", plan.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xmp(entries: &[(&str, bool)]) -> String {
        let li: String = entries
            .iter()
            .enumerate()
            .map(|(i, (op, on))| {
                format!(
                    r#"<rdf:li darktable:num="{i}" darktable:operation="{op}" darktable:enabled="{}" darktable:modversion="1" darktable:params="00" darktable:multi_name="" darktable:multi_priority="0" darktable:blendop_version="14" darktable:blendop_params="00"/>"#,
                    u8::from(*on)
                )
            })
            .collect();
        format!(
            r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:darktable="http://darktable.sf.net/" darktable:history_end="{}"><darktable:history><rdf:Seq>{li}</rdf:Seq></darktable:history></rdf:Description></rdf:RDF></x:xmpmeta>"#,
            entries.len()
        )
    }

    fn preset_of(entries: &[(&str, bool)]) -> &'static str {
        preset(&sidecar::parse(&xmp(entries)).unwrap())
    }

    #[test]
    fn presets() {
        assert_eq!(
            preset_of(&[("exposure", true), ("sharpen", true)]),
            OLD_PRESET
        );
        assert_eq!(preset_of(&[("highpass", true)]), OLD_PRESET);
        assert_eq!(
            preset_of(&[("exposure", true), ("diffuse", true)]),
            NEW_PRESET
        );
        assert_eq!(preset_of(&[("sharpen", false)]), NEW_PRESET);
    }

    #[test]
    fn plan_lines() {
        let dir = std::env::temp_dir().join(format!("photoflow-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.ARW.xmp");
        let b = dir.join("b.ARW.xmp");
        std::fs::write(&a, xmp(&[("sharpen", true)])).unwrap();
        std::fs::write(&b, xmp(&[("exposure", true)])).unwrap();
        let handover = dir.join("handover");
        let plan = dir.join("plan");
        std::fs::write(&handover, format!("{}\n{}\n", a.display(), b.display())).unwrap();
        run(&handover, &plan).unwrap();
        assert_eq!(
            std::fs::read_to_string(&plan).unwrap(),
            format!(
                "{}\tFotobuch\n{}\tFotobuch (neu)\n",
                a.display(),
                b.display()
            )
        );
        std::fs::write(&handover, dir.join("missing.xmp").display().to_string()).unwrap();
        assert!(run(&handover, &plan).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
