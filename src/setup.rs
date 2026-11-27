//! `photoflow setup` (US-17): installs photoflow's darktable script and styles into darktable's
//! configuration directory, from the copies built into the program, so the program and its script
//! always come from the same version. Running it again updates them.
//!
//! The styles are only put next to the script; darktable imports them itself when it starts (the
//! script does so), because only darktable writes its databases (ADR-0001).

use anyhow::{Context, Result};
use std::path::Path;

/// photoflow's darktable script.
pub const SCRIPT: &str = include_str!("../darktable/lua/photoflow.lua");
/// The line in [`SCRIPT`] that records the program's path.
const INSTALLED_LINE: &str = "local INSTALLED = nil -- the program's path, set by photoflow setup";
/// Directory in darktable's configuration directory for the styles (the script's STYLES_DIR).
pub const STYLES_DIR: &str = "photoflow-styles";
/// photoflow's styles: name (with its version) and the style file.
pub const STYLES: &[(&str, &str)] = &[(
    "photoflow Druck v1",
    include_str!("../darktable/styles/photoflow Druck v1.dtstyle"),
)];
const REQUIRE: &str = "require \"photoflow\"";

/// The script with the program's path recorded.
pub fn script(program: &Path) -> String {
    let path = program.to_string_lossy();
    let lua = path.replace('\\', "\\\\").replace('"', "\\\"");
    SCRIPT.replacen(
        INSTALLED_LINE,
        &format!("local INSTALLED = \"{lua}\" -- the program's path, set by photoflow setup"),
        1,
    )
}

/// Whether a luarc line loads photoflow's script.
fn loads_photoflow(line: &str) -> bool {
    let l: String = line
        .split("--")
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_whitespace() && !"()".contains(*c))
        .collect();
    l == "require\"photoflow\"" || l == "require'photoflow'"
}

/// Installs the script and the styles into `darktable_config` for the program at `program`.
/// Returns what it did, one line each.
pub fn install(darktable_config: &Path, program: &Path) -> Result<Vec<String>> {
    let mut done = Vec::new();
    let lua = darktable_config.join("lua");
    std::fs::create_dir_all(&lua).with_context(|| format!("cannot create {}", lua.display()))?;
    let file = lua.join("photoflow.lua");
    let old = std::fs::read_to_string(&file).ok();
    let new = script(program);
    if old.as_deref() != Some(new.as_str()) {
        std::fs::write(&file, &new).with_context(|| format!("cannot write {}", file.display()))?;
    }
    done.push(format!(
        "{} the darktable script {} (it runs {})",
        match old {
            None => "installed",
            Some(o) if o == new => "kept",
            Some(_) => "updated",
        },
        file.display(),
        program.display()
    ));

    let luarc = darktable_config.join("luarc");
    let rc = std::fs::read_to_string(&luarc).unwrap_or_default();
    if rc.lines().any(loads_photoflow) {
        done.push(format!("{} already loads the script", luarc.display()));
    } else {
        let sep = if rc.is_empty() || rc.ends_with('\n') {
            ""
        } else {
            "\n"
        };
        std::fs::write(&luarc, format!("{rc}{sep}{REQUIRE}\n"))
            .with_context(|| format!("cannot write {}", luarc.display()))?;
        done.push(format!("added {REQUIRE} to {}", luarc.display()));
    }

    let styles = darktable_config.join(STYLES_DIR);
    std::fs::create_dir_all(&styles)?;
    for (name, text) in STYLES {
        std::fs::write(styles.join(format!("{name}.dtstyle")), text)?;
    }
    done.push(format!(
        "put the styles {} into {}; darktable imports the missing ones when it starts",
        STYLES
            .iter()
            .map(|(n, _)| format!("\"{n}\""))
            .collect::<Vec<_>>()
            .join(", "),
        styles.display()
    ));

    let rc = std::fs::read_to_string(darktable_config.join("darktablerc")).unwrap_or_default();
    if rc.lines().any(|l| l.trim() == "write_sidecar_files=never") {
        done.push(
            "WARNING: darktable is set to never write sidecar files, which photoflow relies on \
             (preferences → storage → write sidecar file for each image)"
                .into(),
        );
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_records_the_program() {
        assert!(SCRIPT.contains(INSTALLED_LINE));
        let s = script(Path::new("/home/me/bin/photo\"flow"));
        assert!(s.contains(r#"local INSTALLED = "/home/me/bin/photo\"flow""#));
        assert!(!s.contains(INSTALLED_LINE));
    }

    #[test]
    fn luarc_lines_that_load_the_script() {
        for l in [
            "require \"photoflow\"",
            "  require(\"photoflow\")  -- mine",
            "require 'photoflow'",
        ] {
            assert!(loads_photoflow(l), "{l}");
        }
        for l in ["-- require \"photoflow\"", "require \"photoflow_selftest\""] {
            assert!(!loads_photoflow(l), "{l}");
        }
    }
}
