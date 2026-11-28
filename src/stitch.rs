//! Stitching confirmed panorama sets (US-13).
//!
//! The set's photos are exported at full size by darktable-cli, all with the same edit, and
//! stitched by hugin's automatic chain (the assistant aligns and crops, then the stitcher). The
//! panorama lands in the trip folder as "<first> - <last>.tif" and darktable imports it into the
//! film roll; the photos it was stitched from are tagged, and deleting them stays the owner's
//! (ADR-0003). The rendered parts are deleted once darktable has the panorama.
//!
//! Two looks: the tool's day edit (US-9) solved once on the set's middle photo, or the owner's
//! panorama style on darktable's defaults, as darktable applies it to a photo nobody has edited.
//! The other look is stitched as another panorama, "<first> - <last> (<look>).tif"; the first one
//! stays. Nothing is ever overwritten.

use crate::panorama::SET_TAG;
use crate::process::{CLASS_TAG, OPEN_TAG, Photo, Step};
use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The owner's style for panorama parts.
pub const STYLE: &str = "PanoramaV2 (Tageslicht)";
/// The panorama's look: `photoflow|panorama look|day` or `…|my style`.
pub const LOOK_TAG: &str = "photoflow|panorama look|";
/// On the photos a panorama was stitched from: `photoflow|stitched into|<first> - <last>`.
pub const STITCHED_TAG: &str = "photoflow|stitched into|";
/// The class of a stitched panorama.
pub const CLASS: &str = "panorama";
/// Open steps on a set that couldn't be stitched.
pub const NOT_ALIGNED: &str = "panorama: alignment failed";
pub const NAME_TAKEN: &str = "panorama: a file with its name exists";
pub const FAILED: &str = "panorama: stitching failed";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Day,
    Style,
}

impl Look {
    pub fn value(self) -> &'static str {
        match self {
            Look::Day => "day",
            Look::Style => "my style",
        }
    }

    /// In the file name of a panorama in this look that isn't the set's first.
    fn label(self) -> &'static str {
        match self {
            Look::Day => "day look",
            Look::Style => "my style",
        }
    }

    fn from_tags(tags: &[String]) -> Option<Look> {
        tags.iter()
            .filter_map(|t| t.strip_prefix(LOOK_TAG))
            .find_map(|v| match v {
                "day" => Some(Look::Day),
                "my style" => Some(Look::Style),
                _ => None,
            })
    }
}

/// hugin's assistant couldn't connect all photos of the set.
#[derive(Debug)]
pub struct NotAligned(pub String);

impl std::fmt::Display for NotAligned {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "hugin couldn't align the photos: {}", self.0)
    }
}

impl std::error::Error for NotAligned {}

pub trait StitchTools {
    /// Renders `sources` in `look` and stitches them into `target`, which mustn't exist yet.
    /// Returns the folder of the rendered parts, for deleting once darktable has the panorama;
    /// on failure nothing is left behind. A set hugin can't align fails with [`NotAligned`].
    fn stitch(&mut self, sources: &[Photo], look: Look, target: &Path) -> Result<PathBuf>;
}

fn stem(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default()
}

fn is_panorama(p: &Photo) -> bool {
    p.tags.iter().any(|t| *t == format!("{CLASS_TAG}{CLASS}"))
}

/// The plan for the handed-over photos: each set among them is stitched in the look a wish
/// `photoflow|panorama look|…` asks for (the day look without one), unless the set already has a
/// panorama in that look.
pub fn plan(photos: &[Photo], tools: &mut dyn StitchTools) -> Vec<(PathBuf, Vec<Step>)> {
    let mut sets: BTreeMap<String, Vec<&Photo>> = BTreeMap::new();
    for p in photos {
        if let Some(name) = p.tags.iter().find_map(|t| t.strip_prefix(SET_TAG)) {
            sets.entry(name.to_string()).or_default().push(p);
        }
    }
    let mut out = Vec::new();
    for (first, members) in sets {
        let panoramas: Vec<&Photo> = members.iter().copied().filter(|p| is_panorama(p)).collect();
        let mut sources: Vec<Photo> = members
            .iter()
            .filter(|p| !is_panorama(p))
            .map(|p| (*p).clone())
            .collect();
        sources.sort_by_key(|p| stem(&p.raw));
        let look = members
            .iter()
            .find_map(|p| Look::from_tags(&p.wishes))
            .unwrap_or(Look::Day);
        let has_look = |p: &&Photo| Look::from_tags(&p.tags).unwrap_or(Look::Day) == look;
        if sources.len() < 2 || panoramas.iter().any(has_look) {
            continue;
        }
        let name = format!("{first} - {}", stem(&sources[sources.len() - 1].raw));
        let Some(dir) = sources[0].raw.parent() else {
            continue;
        };
        let target = if panoramas.is_empty() {
            dir.join(format!("{name}.tif"))
        } else {
            dir.join(format!("{name} ({}).tif", look.label()))
        };
        let open = |step: &str| -> Vec<(PathBuf, Vec<Step>)> {
            sources
                .iter()
                .map(|s| {
                    (
                        s.sidecar.clone(),
                        vec![Step::Tag(format!("{OPEN_TAG}{step}"))],
                    )
                })
                .collect()
        };
        if target.exists() {
            out.extend(open(NAME_TAKEN));
            continue;
        }
        let parts = match tools.stitch(&sources, look, &target) {
            Ok(dir) => dir,
            Err(e) => {
                eprintln!("{name}: {e:#}");
                out.extend(open(if e.downcast_ref::<NotAligned>().is_some() {
                    NOT_ALIGNED
                } else {
                    FAILED
                }));
                continue;
            }
        };
        for (i, s) in sources.iter().enumerate() {
            let mut steps = vec![
                Step::Untag(format!("{OPEN_TAG}panorama: ")),
                Step::Untag(STITCHED_TAG.into()),
                Step::Tag(format!("{STITCHED_TAG}{name}")),
            ];
            if i == 0 {
                steps.push(Step::Import {
                    file: target.clone(),
                    tags: vec![
                        format!("{CLASS_TAG}{CLASS}"),
                        format!("{SET_TAG}{first}"),
                        format!("{LOOK_TAG}{}", look.value()),
                    ],
                });
            }
            out.push((s.sidecar.clone(), steps));
        }
        // last, once darktable has the panorama
        out.push((sources[0].sidecar.clone(), vec![Step::Cleanup(parts)]));
    }
    out
}

/// `photoflow stitch <hand-over> <plan>`.
pub fn run(handover: &Path, plan_file: &Path, tools: &mut dyn StitchTools) -> Result<()> {
    let text = std::fs::read_to_string(handover)
        .with_context(|| format!("cannot read {}", handover.display()))?;
    let h = crate::process::parse_handover(&text)?;
    crate::process::write_plan(plan_file, &plan(&h.photos, tools))
}

/// A sidecar for a photo nobody has edited: darktable applies its defaults, then the style.
const UNEDITED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description rdf:about="" xmlns:darktable="http://darktable.sf.net/" darktable:xmp_version="5" darktable:raw_params="0" darktable:auto_presets_applied="0" darktable:history_end="0" darktable:iop_order_version="4">
<darktable:masks_history><rdf:Seq/></darktable:masks_history>
<darktable:history><rdf:Seq/></darktable:history>
</rdf:Description></rdf:RDF></x:xmpmeta>
"#;

/// Stitching with darktable-cli and hugin.
pub struct RealStitch<'a> {
    cfg: &'a crate::config::Config,
    tools: crate::process::RealTools<'a>,
}

impl<'a> RealStitch<'a> {
    pub fn new(cfg: &'a crate::config::Config) -> Result<Self> {
        Ok(Self {
            cfg,
            tools: crate::process::RealTools::new(cfg)?,
        })
    }

    fn stitch_in(
        &mut self,
        dir: &Path,
        sources: &[Photo],
        look: Look,
        target: &Path,
    ) -> Result<()> {
        use crate::process::Tools;
        let dt = crate::darktable::Darktable::prepare(
            &self.cfg.darktable.cli,
            &self.cfg.darktable_config_dir()?,
            &dir.join("darktable"),
        )?;
        let edit = dir.join("edit.xmp");
        match look {
            Look::Day => {
                // one edit for all parts: the same white balance and exposure everywhere
                let middle = &sources[sources.len() / 2];
                let text = self.tools.sidecar_text(middle)?;
                let wanted = crate::day_edit::Wanted {
                    look: crate::day_edit::Look::Agx,
                    dehaze: false,
                };
                let solved = self.tools.day_edit(middle, &text, wanted)?;
                std::fs::write(&edit, solved.xmp)?;
            }
            Look::Style => std::fs::write(&edit, UNEDITED)?,
        }
        let mut parts = Vec::new();
        for s in sources {
            let part = dir.join(format!("{}.tif", stem(&s.raw)));
            match look {
                Look::Day => dt.export_tiff(&s.raw, &edit, &part, false, None)?,
                Look::Style => dt.export_tiff(&s.raw, &edit, &part, true, Some(STYLE))?,
            }
            parts.push(part);
        }
        let pto = dir.join("panorama.pto");
        let hugin = &self.cfg.hugin;
        let run = |cmd: &mut Command, what: &str| -> Result<std::process::Output> {
            cmd.current_dir(dir)
                .output()
                .with_context(|| format!("cannot run {what}"))
        };
        let out = run(
            Command::new(&hugin.pto_gen)
                .arg("-o")
                .arg(&pto)
                .args(&parts),
            &hugin.pto_gen,
        )?;
        if !out.status.success() {
            bail!("pto_gen failed: {}", tail(&out));
        }
        // aligns (control points, optimisation, straightening) and crops
        let out = run(
            Command::new(&hugin.executor).arg("--assistant").arg(&pto),
            &hugin.executor,
        )?;
        if !out.status.success() {
            return Err(NotAligned(tail(&out)).into());
        }
        let prefix = dir.join("panorama");
        let out = run(
            Command::new(&hugin.executor)
                .arg("--stitching")
                .arg(format!("--prefix={}", prefix.display()))
                .arg(&pto),
            &hugin.executor,
        )?;
        let result = prefix.with_extension("tif");
        if !out.status.success() || !result.is_file() {
            bail!("hugin's stitcher made no panorama: {}", tail(&out));
        }
        // next to the target first, so the panorama appears in one piece; never over a file
        let tmp = target.with_extension("tif.photoflow");
        std::fs::copy(&result, &tmp).with_context(|| format!("cannot write {}", tmp.display()))?;
        if target.exists() {
            let _ = std::fs::remove_file(&tmp);
            bail!("{} exists", target.display());
        }
        std::fs::rename(&tmp, target)?;
        Ok(())
    }
}

fn tail(out: &std::process::Output) -> String {
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(6)..].join(" | ")
}

impl StitchTools for RealStitch<'_> {
    fn stitch(&mut self, sources: &[Photo], look: Look, target: &Path) -> Result<PathBuf> {
        let dir = self.cfg.data_dir()?.join("stitch").join(format!(
            "{}-{}",
            stem(target),
            std::process::id()
        ));
        if dir.exists() {
            std::fs::remove_dir_all(&dir)?;
        }
        std::fs::create_dir_all(&dir)?;
        match self.stitch_in(&dir, sources, look, target) {
            Ok(()) => Ok(dir),
            Err(e) => {
                let _ = std::fs::remove_dir_all(&dir);
                Err(e)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo(raw: &str, tags: &[&str], wishes: &[&str]) -> Photo {
        Photo {
            raw: PathBuf::from(raw),
            sidecar: PathBuf::from(format!("{raw}.xmp")),
            altered: false,
            tags: tags.iter().map(|t| t.to_string()).collect(),
            wishes: wishes.iter().map(|t| t.to_string()).collect(),
        }
    }

    /// Records the stitches; fails as a set that doesn't align when told to.
    #[derive(Default)]
    struct Fake {
        stitched: Vec<(Vec<PathBuf>, Look, PathBuf)>,
        not_aligned: bool,
    }

    impl StitchTools for Fake {
        fn stitch(&mut self, s: &[Photo], look: Look, target: &Path) -> Result<PathBuf> {
            if self.not_aligned {
                return Err(NotAligned("2 image groups".into()).into());
            }
            self.stitched.push((
                s.iter().map(|p| p.raw.clone()).collect(),
                look,
                target.into(),
            ));
            Ok(PathBuf::from("/work/parts"))
        }
    }

    const SET: &str = "photoflow|panorama|_DSC8266";

    fn set() -> Vec<Photo> {
        ["/t/_DSC8267.ARW", "/t/_DSC8266.ARW", "/t/_DSC8268.ARW"]
            .iter()
            .map(|r| photo(r, &[SET], &[]))
            .collect()
    }

    fn steps_of<'a>(plan: &'a [(PathBuf, Vec<Step>)], sidecar: &str) -> Vec<&'a Step> {
        plan.iter()
            .filter(|(s, _)| s == Path::new(sidecar))
            .flat_map(|(_, st)| st)
            .collect()
    }

    fn imported(plan: &[(PathBuf, Vec<Step>)]) -> Vec<(&PathBuf, &Vec<String>)> {
        plan.iter()
            .flat_map(|(_, s)| s)
            .filter_map(|s| match s {
                Step::Import { file, tags } => Some((file, tags)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_set_is_stitched_into_its_folder_and_imported() {
        let mut fake = Fake::default();
        let p = plan(&set(), &mut fake);
        assert_eq!(fake.stitched.len(), 1);
        let (sources, look, target) = &fake.stitched[0];
        assert_eq!(sources[0], PathBuf::from("/t/_DSC8266.ARW"), "in order");
        assert_eq!(*look, Look::Day);
        assert_eq!(*target, PathBuf::from("/t/_DSC8266 - _DSC8268.tif"));
        assert_eq!(
            imported(&p),
            vec![(
                target,
                &vec![
                    "photoflow|class|panorama".to_string(),
                    SET.into(),
                    "photoflow|panorama look|day".into()
                ]
            )]
        );
        for s in [
            "/t/_DSC8266.ARW.xmp",
            "/t/_DSC8267.ARW.xmp",
            "/t/_DSC8268.ARW.xmp",
        ] {
            assert!(
                steps_of(&p, s).contains(&&Step::Tag(
                    "photoflow|stitched into|_DSC8266 - _DSC8268".into()
                )),
                "{s}"
            );
        }
        // the parts go last, after the import
        assert_eq!(
            p.last().unwrap().1,
            vec![Step::Cleanup("/work/parts".into())]
        );
    }

    #[test]
    fn a_set_that_doesnt_align_is_an_open_step() {
        let mut fake = Fake {
            not_aligned: true,
            ..Default::default()
        };
        let p = plan(&set(), &mut fake);
        for s in [
            "/t/_DSC8266.ARW.xmp",
            "/t/_DSC8267.ARW.xmp",
            "/t/_DSC8268.ARW.xmp",
        ] {
            assert_eq!(
                steps_of(&p, s),
                vec![&Step::Tag(format!("{OPEN_TAG}{NOT_ALIGNED}"))]
            );
        }
    }

    fn with_panorama(wish: &str) -> Vec<Photo> {
        let mut photos = set();
        photos.push(photo(
            "/t/_DSC8266 - _DSC8268.tif",
            &[
                SET,
                "photoflow|class|panorama",
                "photoflow|panorama look|day",
            ],
            &[wish],
        ));
        photos
    }

    #[test]
    fn the_other_look_is_another_panorama_next_to_the_first() {
        let mut fake = Fake::default();
        let p = plan(
            &with_panorama("photoflow|panorama look|my style"),
            &mut fake,
        );
        let (sources, look, target) = &fake.stitched[0];
        assert_eq!(sources.len(), 3, "not the panorama itself");
        assert_eq!(*look, Look::Style);
        assert_eq!(
            *target,
            PathBuf::from("/t/_DSC8266 - _DSC8268 (my style).tif")
        );
        assert_eq!(imported(&p)[0].1[2], "photoflow|panorama look|my style");
        assert!(
            steps_of(&p, "/t/_DSC8266 - _DSC8268.tif.xmp").is_empty(),
            "the first stays"
        );
    }

    #[test]
    fn a_look_the_set_has_already_isnt_stitched_again() {
        let mut fake = Fake::default();
        let p = plan(&with_panorama("photoflow|panorama look|day"), &mut fake);
        assert!(fake.stitched.is_empty());
        assert!(p.is_empty());
    }

    #[test]
    fn an_existing_file_isnt_overwritten() {
        let dir =
            std::env::temp_dir().join(format!("photoflow-stitch-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("_DSC1 - _DSC2.tif"), "mine").unwrap();
        let photos: Vec<Photo> = ["_DSC1.ARW", "_DSC2.ARW"]
            .iter()
            .map(|n| {
                photo(
                    &dir.join(n).to_string_lossy(),
                    &["photoflow|panorama|_DSC1"],
                    &[],
                )
            })
            .collect();
        let mut fake = Fake::default();
        let p = plan(&photos, &mut fake);
        assert!(fake.stitched.is_empty());
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].1, vec![Step::Tag(format!("{OPEN_TAG}{NAME_TAKEN}"))]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
