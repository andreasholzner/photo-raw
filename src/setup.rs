//! `photoflow setup` (US-17): installs photoflow's darktable script and styles into darktable's
//! configuration directory, from the copies built into the program, so the program and its script
//! always come from the same version. Running it again updates them.
//!
//! The styles are only put next to the script; darktable imports them itself when it starts (the
//! script does so), because only darktable writes its databases (ADR-0001).

use crate::config::{DarktableConfig, HuginConfig};
use anyhow::{Context, Result};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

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
/// photoflow's block in darktable's user.css: the colour of the panel's warning (US-16), whose
/// label the script names `photoflow-warning`. Setup replaces the block, the rest is the owner's.
const CSS_BEGIN: &str =
    "/* photoflow: the colour of its warning; photoflow setup rewrites this block */";
const CSS_END: &str = "/* photoflow end */";
const CSS_RULE: &str = "#photoflow-warning { color: #af1628; }";
/// darktable's preference "modify selected theme with CSS tweaks below", which makes it read
/// user.css; it lives in darktablerc-common, which darktable reads before darktablerc.
const USERCSS_ON: &str = "themes/usercss=TRUE";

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

/// One line of setup's report: a check or an action, and whether it succeeded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub ok: bool,
    pub text: String,
}

impl Outcome {
    pub fn ok(text: impl Into<String>) -> Self {
        Self {
            ok: true,
            text: text.into(),
        }
    }

    pub fn fail(text: impl Into<String>) -> Self {
        Self {
            ok: false,
            text: text.into(),
        }
    }

    /// The line as printed: `[ OK ] …` or `[FAIL] …`, the mark green or red with `colour`.
    pub fn line(&self, colour: bool) -> String {
        let (mark, ansi) = if self.ok {
            (" OK ", "32")
        } else {
            ("FAIL", "31")
        };
        if colour {
            format!("[\x1b[1;{ansi}m{mark}\x1b[0m] {}", self.text)
        } else {
            format!("[{mark}] {}", self.text)
        }
    }
}

/// Installs the script and the styles into `darktable_config` for the program at `program`.
/// Returns what it did and checked, one outcome each.
pub fn install(darktable_config: &Path, program: &Path) -> Result<Vec<Outcome>> {
    let mut done = Vec::new();
    let lua = darktable_config.join("lua");
    std::fs::create_dir_all(&lua).with_context(|| format!("cannot create {}", lua.display()))?;
    let file = lua.join("photoflow.lua");
    let old = std::fs::read_to_string(&file).ok();
    let new = script(program);
    if old.as_deref() != Some(new.as_str()) {
        std::fs::write(&file, &new).with_context(|| format!("cannot write {}", file.display()))?;
    }
    done.push(Outcome::ok(format!(
        "{} the darktable script {} (it runs {})",
        match old {
            None => "installed",
            Some(o) if o == new => "kept",
            Some(_) => "updated",
        },
        file.display(),
        program.display()
    )));

    let luarc = darktable_config.join("luarc");
    let rc = std::fs::read_to_string(&luarc).unwrap_or_default();
    if rc.lines().any(loads_photoflow) {
        done.push(Outcome::ok(format!(
            "{} already loads the script",
            luarc.display()
        )));
    } else {
        let sep = if rc.is_empty() || rc.ends_with('\n') {
            ""
        } else {
            "\n"
        };
        std::fs::write(&luarc, format!("{rc}{sep}{REQUIRE}\n"))
            .with_context(|| format!("cannot write {}", luarc.display()))?;
        done.push(Outcome::ok(format!(
            "added {REQUIRE} to {}",
            luarc.display()
        )));
    }

    let styles = darktable_config.join(STYLES_DIR);
    std::fs::create_dir_all(&styles)?;
    for (name, text) in STYLES {
        std::fs::write(styles.join(format!("{name}.dtstyle")), text)?;
    }
    done.push(Outcome::ok(format!(
        "put the styles {} into {}; darktable imports the missing ones when it starts",
        STYLES
            .iter()
            .map(|(n, _)| format!("\"{n}\""))
            .collect::<Vec<_>>()
            .join(", "),
        styles.display()
    )));

    let css = darktable_config.join("user.css");
    let old = std::fs::read_to_string(&css).unwrap_or_default();
    let new = with_photoflow_css(&old);
    if new != old {
        std::fs::write(&css, &new).with_context(|| format!("cannot write {}", css.display()))?;
    }
    let common = darktable_config.join("darktablerc-common");
    let old = std::fs::read_to_string(&common).unwrap_or_default();
    let new = with_usercss_on(&old);
    if new != old {
        std::fs::write(&common, &new)
            .with_context(|| format!("cannot write {}", common.display()))?;
    }
    done.push(Outcome::ok(format!(
        "coloured the panel's warning in {} and switched on darktable's preference \
         \"modify selected theme with CSS tweaks below\"",
        css.display()
    )));

    let rc = std::fs::read_to_string(darktable_config.join("darktablerc")).unwrap_or_default();
    done.push(
        if rc.lines().any(|l| l.trim() == "write_sidecar_files=never") {
            Outcome::fail(
                "darktable is set to never write sidecar files, which photoflow relies on \
             (preferences → storage → write sidecar file for each image)",
            )
        } else {
            Outcome::ok("darktable writes sidecar files")
        },
    );

    done.push(match running_darktable(darktable_config) {
        Some(pid) => Outcome::fail(format!(
            "darktable is running (process {pid}): quit it, then run photoflow setup again; \
             when it quits it switches the preference for user.css off again, and it only loads \
             the script when it starts"
        )),
        None => Outcome::ok("darktable isn't running: it loads the script when it starts"),
    });
    Ok(done)
}

/// user.css with photoflow's block, replacing an earlier one; the owner's own rules stay.
fn with_photoflow_css(css: &str) -> String {
    let block = format!("{CSS_BEGIN}\n{CSS_RULE}\n{CSS_END}\n");
    if let (Some(b), Some(e)) = (css.find(CSS_BEGIN), css.find(CSS_END))
        && b < e
    {
        let after = &css[e + CSS_END.len()..];
        let rest = after.strip_prefix('\n').unwrap_or(after);
        return format!("{}{block}{rest}", &css[..b]);
    }
    let sep = if css.is_empty() || css.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    format!("{css}{sep}{block}")
}

/// darktablerc-common with the user.css preference switched on.
fn with_usercss_on(rc: &str) -> String {
    let mut lines: Vec<&str> = rc
        .lines()
        .filter(|l| !l.starts_with("themes/usercss="))
        .collect();
    lines.push(USERCSS_ON);
    lines.join("\n") + "\n"
}

/// The process of a darktable using this configuration: darktable keeps its library's process
/// in `<library>.lock` next to it, by default in the configuration directory.
fn running_darktable(darktable_config: &Path) -> Option<u32> {
    std::fs::read_dir(darktable_config)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".db.lock"))
        .filter_map(|e| {
            std::fs::read_to_string(e.path())
                .ok()?
                .trim_matches(|c: char| c == '\0' || c.is_whitespace())
                .parse::<u32>()
                .ok()
        })
        .find(|pid| Path::new(&format!("/proc/{pid}")).exists())
}

/// Where `program` is: a name is looked up in `path` (like `$PATH`), a path (with a `/`) is taken
/// as it is; `None` if it isn't there or can't be run.
pub fn find_tool(program: &str, path: Option<&OsStr>) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let runnable = |p: &Path| {
        p.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if program.contains('/') {
        let p = PathBuf::from(program);
        return runnable(&p).then_some(p);
    }
    std::env::split_paths(path?)
        .map(|dir| dir.join(program))
        .find(|p| runnable(p))
}

/// The programs photoflow runs, with what it needs them for, from the configuration.
pub fn tools<'a>(dt: &'a DarktableConfig, hugin: &'a HuginConfig) -> Vec<(&'a str, &'static str)> {
    vec![
        (dt.cli.as_str(), "renders and checks photos"),
        (dt.app.as_str(), "the editor; the self-test's scenarios"),
        (hugin.pto_gen.as_str(), "stitching panoramas"),
        (hugin.executor.as_str(), "stitching panoramas"),
        ("curl", "downloads the sky model once"),
        ("xvfb-run", "the self-test's scenarios, on a virtual screen"),
    ]
}

/// One line per program: found (with its path) or not.
pub fn check_tools(dt: &DarktableConfig, hugin: &HuginConfig) -> Vec<Outcome> {
    let path = std::env::var_os("PATH");
    let tools = tools(dt, hugin);
    let width = tools.iter().map(|(p, _)| p.len()).max().unwrap_or(0);
    tools
        .into_iter()
        .map(
            |(program, purpose)| match find_tool(program, path.as_deref()) {
                Some(p) => Outcome::ok(format!("{program:width$}  {}  ({purpose})", p.display())),
                None => Outcome::fail(format!("{program:width$}  not found  ({purpose})")),
            },
        )
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_are_found_in_the_path_or_by_their_path() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("photoflow-tools-{}", std::process::id()));
        let (a, b) = (dir.join("a"), dir.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let tool = b.join("pto_gen");
        std::fs::write(&tool, "#!/bin/sh\n").unwrap();
        std::fs::write(a.join("pto_gen"), "not runnable").unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = std::env::join_paths([&a, &b]).unwrap();

        assert_eq!(find_tool("pto_gen", Some(&path)), Some(tool.clone()));
        assert_eq!(find_tool("hugin_executor", Some(&path)), None);
        assert_eq!(find_tool(tool.to_str().unwrap(), None), Some(tool.clone()));
        assert_eq!(find_tool(a.join("pto_gen").to_str().unwrap(), None), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_script_records_the_program() {
        assert!(SCRIPT.contains(INSTALLED_LINE));
        let s = script(Path::new("/home/me/bin/photo\"flow"));
        assert!(s.contains(r#"local INSTALLED = "/home/me/bin/photo\"flow""#));
        assert!(!s.contains(INSTALLED_LINE));
    }

    #[test]
    fn outcome_lines() {
        assert_eq!(Outcome::ok("done").line(false), "[ OK ] done");
        assert_eq!(Outcome::fail("missing").line(false), "[FAIL] missing");
        assert_eq!(
            Outcome::ok("done").line(true),
            "[\x1b[1;32m OK \x1b[0m] done"
        );
        assert_eq!(
            Outcome::fail("missing").line(true),
            "[\x1b[1;31mFAIL\x1b[0m] missing"
        );
    }

    #[test]
    fn the_warning_css_block_is_added_once_and_updated() {
        let block = format!("{CSS_BEGIN}\n{CSS_RULE}\n{CSS_END}\n");
        assert_eq!(with_photoflow_css(""), block);
        let mine = "/* mine */\nlabel { color: red; }";
        let once = with_photoflow_css(mine);
        assert_eq!(once, format!("{mine}\n{block}"));
        assert_eq!(with_photoflow_css(&once), once);
        let older = format!(
            "a {{}}\n{CSS_BEGIN}\n#photoflow-warning {{ color: red; }}\n{CSS_END}\nb {{}}\n"
        );
        assert_eq!(
            with_photoflow_css(&older),
            format!("a {{}}\n{block}b {{}}\n")
        );
    }

    #[test]
    fn the_user_css_preference_is_switched_on() {
        assert_eq!(with_usercss_on(""), "themes/usercss=TRUE\n");
        assert_eq!(
            with_usercss_on("ui_last/theme=darktable-elegant-grey\nthemes/usercss=FALSE\n"),
            "ui_last/theme=darktable-elegant-grey\nthemes/usercss=TRUE\n"
        );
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
