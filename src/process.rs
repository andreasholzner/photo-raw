//! One processing run over the photos darktable hands over (US-8).
//!
//! The Lua layer in darktable decides which photos are handed over (the newly imported ones, or
//! the ones the owner starts the tool on), makes darktable rewrite their sidecars, and writes a
//! hand-over file: what darktable knows about each photo. The tool decides every photo on its
//! own and writes a plan; the Lua layer carries it out in darktable, which stays the only writer
//! of its library and of the sidecars (ADR-0001). Open steps and reports are tags (ADR-0002).
//!
//! Both files are tab-separated text in UTF-8; tag lists are separated by U+001F.
//!
//! Hand-over:
//! ```text
//! darkroom<TAB>0|1
//! photo<TAB><raw path><TAB><sidecar path><TAB>0|1 (altered)<TAB><tags>
//! ```
//! Plan, one or more lines per photo, in this order; a photo is named by its sidecar path, which
//! tells darktable's duplicates of one raw apart:
//! ```text
//! <sidecar><TAB>clear            remove the tool's earlier class, open-step and report tags
//! <sidecar><TAB>apply<TAB><xmp>  replace the photo's history with this sidecar's, and remove
//!                                the fingerprint tag of the tool's earlier edit
//! <sidecar><TAB>tag<TAB><name>   attach a tag
//! <sidecar><TAB>untag<TAB><prefix>  detach every tag starting with this
//! <sidecar><TAB>duplicate<TAB><xmp><TAB><tags>  make a duplicate with this history and these
//!                                tags (US-10)
//! <sidecar><TAB>remove           remove this duplicate from darktable (US-10)
//! ```
//! A photo whose edit is already what its switches ask for gets no lines: nothing changes.

use crate::classify::{self, Class};
use crate::day_edit::{self, Wanted};
use crate::edit_state::edit_tag;
use crate::edit_state::{EditState, LibraryState, edit_state};
use crate::sidecar;
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

/// The photo's class, as decided by the tool.
pub const CLASS_TAG: &str = "photoflow|class|";
/// An open step for the owner (ADR-0002).
pub const OPEN_TAG: &str = "photoflow|open|";
/// Why the tool left a photo alone.
pub const LEFT_TAG: &str = "photoflow|left alone|";
/// Tags a `clear` removes: what a new run decides afresh.
pub const CLEARED_PREFIXES: [&str; 3] = [CLASS_TAG, OPEN_TAG, LEFT_TAG];

/// What darktable knows about one handed-over photo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Photo {
    pub raw: PathBuf,
    pub sidecar: PathBuf,
    pub altered: bool,
    pub tags: Vec<String>,
    /// Choices made with a button of the to-do panel (US-14), as tags: they replace the photo's
    /// tags with the same prefix for this run, and are set on it only once its edit has them.
    pub wishes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handover {
    /// darktable showed the darkroom when it handed the photos over.
    pub darkroom_open: bool,
    pub photos: Vec<Photo>,
    /// Photos of the same folders that weren't handed over but carry a night's sky colour
    /// (US-10): their night keeps its choice. Only their raw and tags are known.
    pub night_colours: Vec<Photo>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Clear,
    Apply(PathBuf),
    Tag(String),
    Untag(String),
    Duplicate {
        xmp: PathBuf,
        tags: Vec<String>,
    },
    Remove,
    /// A new file for darktable to import into the photo's film roll, with tags (US-13).
    Import {
        file: PathBuf,
        tags: Vec<String>,
    },
    /// A work folder of the tool's to delete once darktable has carried out the plan (US-13).
    Cleanup(PathBuf),
}

/// What a processing run needs besides the hand-over: darktable-cli, the photos' files.
pub trait Tools {
    /// Day, night, aurora or a question (EXIF, and the aurora check for night photos).
    fn classify(&mut self, p: &Photo) -> Result<Class>;
    fn sidecar_text(&mut self, p: &Photo) -> Result<String>;
    /// The tool's earlier edit lacks a step every edit has now (the lens correction, US-3).
    fn outdated(&mut self, _history: &sidecar::History) -> bool {
        false
    }
    /// Solves the day edit's exposure by rendering (US-9).
    fn day_edit(&mut self, p: &Photo, sidecar: &str, wanted: Wanted) -> Result<day_edit::Solved>;
    /// Share of the frame with clipped raw highlights (US-9).
    fn clipped_share(&mut self, p: &Photo) -> Result<f64>;
    /// Solves the aurora edit in a sky colour by rendering (US-10).
    fn aurora_edit(
        &mut self,
        p: &Photo,
        sidecar: &str,
        colour: crate::aurora_edit::SkyColour,
    ) -> Result<crate::aurora_edit::Solved>;
    /// Solves the night edit by rendering (US-21); `None` when the sky is too bright for it
    /// (twilight, blue hour).
    fn night_edit(&mut self, p: &Photo, sidecar: &str)
    -> Result<Option<crate::night_edit::Solved>>;
    /// Writes an edit for darktable to apply, named after the photo's sidecar; returns its path.
    fn write_edit(&mut self, p: &Photo, xmp: &str) -> Result<PathBuf>;
    /// When and with which focal length the photo was taken (US-12).
    fn capture(&mut self, p: &Photo) -> Result<crate::exif::Capture>;
    /// Why automatic edits are blocked, if they are (a darktable upgrade, US-9).
    fn edits_blocked(&mut self) -> Result<Option<String>>;
    /// `done` of `total` steps are done (US-28).
    fn progress(&mut self, _done: usize, _total: usize) {}
}

/// The open steps and reports of US-9.
pub const CHECK_EXPOSURE: &str = "check exposure";
pub const SNOW_CHECK_LOOK: &str = "snow: check look";
pub const LOOK_CONFLICT: &str = "look: agx or sigmoid?";
/// US-21: a night photo whose sky is too bright for the night edit.
pub const NIGHT_CHECK_LOOK: &str = "night: check look";

pub fn parse_handover(text: &str) -> Result<Handover> {
    let mut darkroom_open = None;
    let mut photos = Vec::new();
    let mut night_colours = Vec::new();
    let list = |t: &str| -> Vec<String> {
        t.split('\u{1f}')
            .filter(|t| !t.is_empty())
            .map(String::from)
            .collect()
    };
    for (n, line) in text.lines().enumerate().filter(|(_, l)| !l.is_empty()) {
        let f: Vec<&str> = line.split('\t').collect();
        match f.as_slice() {
            ["darkroom", v] => darkroom_open = Some(*v == "1"),
            ["photo", raw, sidecar, altered, tags, wishes @ ..] if wishes.len() <= 1 => photos
                .push(Photo {
                    raw: PathBuf::from(raw),
                    sidecar: PathBuf::from(sidecar),
                    altered: *altered == "1",
                    tags: list(tags),
                    wishes: wishes.first().map(|w| list(w)).unwrap_or_default(),
                }),
            ["night colour", raw, tags] => night_colours.push(Photo {
                raw: PathBuf::from(raw),
                sidecar: PathBuf::new(),
                altered: false,
                tags: list(tags),
                wishes: Vec::new(),
            }),
            _ => bail!("hand-over line {}: unexpected {line:?}", n + 1),
        }
    }
    Ok(Handover {
        darkroom_open: darkroom_open.context("hand-over without a darkroom line")?,
        photos,
        night_colours,
    })
}

/// The plan for the handed-over photos: each photo is decided on its own (aurora photos with
/// their night's sky colour), then the photos are looked at together for comparison duplicates
/// (US-10) and panorama proposals (US-12). Each photo is a step of the progress, the photos
/// together one last step (US-28).
pub fn plan(handover: &Handover, tools: &mut dyn Tools) -> Vec<(PathBuf, Vec<Step>)> {
    use crate::nights;
    let wished = Handover {
        darkroom_open: handover.darkroom_open,
        photos: handover.photos.iter().map(with_wishes).collect(),
        night_colours: Vec::new(),
    };
    // the nights of the photos that weren't handed over, for their nights' choices
    let others: Vec<(Option<i64>, &Vec<String>)> = handover
        .night_colours
        .iter()
        .map(|p| {
            (
                tools.capture(p).ok().map(|c| nights::night(c.time)),
                &p.tags,
            )
        })
        .collect();
    let handover = &wished;
    let captures: Vec<Option<crate::exif::Capture>> = handover
        .photos
        .iter()
        .map(|p| tools.capture(p).ok())
        .collect();
    let night_of: Vec<Option<i64>> = captures
        .iter()
        .map(|c| c.map(|c| nights::night(c.time)))
        .collect();
    let choice_of = |night: Option<i64>| -> nights::Choice {
        nights::choice(
            handover
                .photos
                .iter()
                .zip(&night_of)
                .filter(|(_, n)| night.is_some() && **n == night)
                .map(|(p, _)| &p.tags)
                .chain(
                    others
                        .iter()
                        .filter(|(n, _)| night.is_some() && *n == night)
                        .map(|(_, t)| *t),
                ),
        )
    };
    let mut aurora_originals = Vec::new();
    let mut plan: Vec<(PathBuf, Vec<Step>)> = Vec::new();
    let total = handover.photos.len() + 1;
    for (i, p) in handover.photos.iter().enumerate() {
        tools.progress(i, total);
        let mut aurora = false;
        let mut edit = None;
        let choice = choice_of(night_of[i]);
        let steps = match decide(
            handover.darkroom_open,
            p,
            tools,
            choice,
            &mut aurora,
            &mut edit,
        ) {
            Ok(steps) => {
                let mut steps = steps.unwrap_or_default();
                for w in p.wishes.iter().filter(|w| honoured(w, edit)) {
                    steps.push(Step::Untag(wish_prefix(w).to_string()));
                    steps.push(Step::Tag(w.clone()));
                }
                steps
            }
            Err(e) => {
                eprintln!("{}: {e:#}", p.raw.display());
                vec![
                    Step::Clear,
                    Step::Tag(format!("{LEFT_TAG}could not be processed")),
                ]
            }
        };
        if aurora {
            aurora_originals.push(i);
        }
        plan.push((p.sidecar.clone(), steps));
    }
    tools.progress(handover.photos.len(), total);
    if !handover.darkroom_open {
        compare_colours(
            handover,
            tools,
            &captures,
            &night_of,
            &choice_of,
            &aurora_originals,
            &mut plan,
        );
        propose_panoramas(handover, &captures, &mut plan);
    }
    plan
}

/// The photo with its wishes in place of its tags with the same prefix.
fn with_wishes(p: &Photo) -> Photo {
    let mut tags: Vec<String> = p
        .tags
        .iter()
        .filter(|t| !p.wishes.iter().any(|w| t.starts_with(wish_prefix(w))))
        .cloned()
        .collect();
    tags.extend(p.wishes.iter().cloned());
    Photo { tags, ..p.clone() }
}

/// The part of a wish that names the choice: up to its last "|".
fn wish_prefix(wish: &str) -> &str {
    wish.rfind('|').map_or(wish, |i| &wish[..=i])
}

/// Whether the photo's edit, the tool's edit of this kind (`None`: no edit of the tool's), has
/// the wish: the day look and dehaze only a day edit, the sky colour only an aurora edit.
fn honoured(wish: &str, edit: Option<&str>) -> bool {
    let needs = match wish_prefix(wish) {
        day_edit::LOOK_TAG | day_edit::DEHAZE_TAG => Some("day"),
        crate::nights::SKY_COLOUR_TAG => Some("aurora"),
        _ => None,
    };
    edit.is_some() && (needs.is_none() || needs == edit)
}

/// Comparison duplicates in the other colour for undecided nights (US-10).
fn compare_colours(
    handover: &Handover,
    tools: &mut dyn Tools,
    captures: &[Option<crate::exif::Capture>],
    night_of: &[Option<i64>],
    choice_of: &dyn Fn(Option<i64>) -> crate::nights::Choice,
    aurora_originals: &[usize],
    plan: &mut [(PathBuf, Vec<Step>)],
) {
    use crate::nights;
    let mut keys: Vec<i64> = aurora_originals
        .iter()
        .filter_map(|&i| night_of[i])
        .collect();
    keys.sort();
    keys.dedup();
    for key in keys {
        let mut photos: Vec<usize> = aurora_originals
            .iter()
            .copied()
            .filter(|&i| night_of[i] == Some(key))
            .collect();
        let choice = choice_of(Some(key));
        if choice != nights::Choice::Undecided {
            continue;
        }
        photos.sort_by(|&a, &b| {
            let t = |i: usize| captures[i].map_or(0.0, |c| c.time);
            t(a).total_cmp(&t(b))
                .then_with(|| handover.photos[a].raw.cmp(&handover.photos[b].raw))
        });
        for k in nights::comparisons(photos.len()) {
            let i = photos[k];
            let p = &handover.photos[i];
            if p.tags.iter().any(|t| t == nights::COMPARED_TAG) {
                continue;
            }
            let other = nights::photo_colour(&p.tags, choice).other();
            let result = (|| -> Result<Step> {
                let text = tools.sidecar_text(p)?;
                let solved = tools.aurora_edit(p, &text, other)?;
                let dup = Photo {
                    sidecar: p.sidecar.with_extension("comparison.xmp"),
                    ..p.clone()
                };
                let xmp = tools.write_edit(&dup, &solved.xmp)?;
                Ok(Step::Duplicate {
                    xmp,
                    tags: vec![
                        format!("{CLASS_TAG}aurora"),
                        format!("{}{}", nights::SKY_TAG, other.name()),
                        format!("{}{}", nights::COMPARISON_TAG, other.name()),
                        edit_tag(&sidecar::parse(&solved.xmp)?),
                    ],
                })
            })();
            match result {
                Ok(step) => {
                    plan[i].1.push(step);
                    plan[i].1.push(Step::Tag(nights::COMPARED_TAG.to_string()));
                }
                Err(e) => eprintln!("{}: comparison: {e:#}", p.raw.display()),
            }
        }
    }
}

/// Proposes panorama sets among the handed-over photos and replaces their earlier proposals.
fn propose_panoramas(
    handover: &Handover,
    captures: &[Option<crate::exif::Capture>],
    plan: &mut [(PathBuf, Vec<Step>)],
) {
    use crate::panorama::{self, Shot};
    let mut shots = Vec::new();
    for (i, (p, capture)) in handover.photos.iter().zip(captures).enumerate() {
        let capture = *capture;
        // darktable's duplicates of a raw count once, as the first of them (US-10)
        let duplicate = handover.photos[..i].iter().any(|q| q.raw == p.raw)
            || plan[i].1.contains(&Step::Remove);
        shots.push(Shot {
            name: p
                .raw
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string(),
            time: capture.map_or(f64::NAN, |c| c.time),
            focal_mm: capture.and_then(|c| c.focal_mm),
            excluded: capture.is_none() || duplicate || panorama::excluded(&p.tags),
        });
    }
    let open = format!("{OPEN_TAG}{}", panorama::OPEN_STEP);
    for (i, shot) in shots.iter().enumerate() {
        if !shot.excluded {
            plan[i]
                .1
                .push(Step::Untag(panorama::PROPOSAL_TAG.to_string()));
            plan[i].1.push(Step::Untag(open.clone()));
        }
    }
    for set in panorama::proposals(&shots) {
        let name = &shots[set[0]].name;
        for &i in &set {
            plan[i]
                .1
                .push(Step::Tag(format!("{}{name}", panorama::PROPOSAL_TAG)));
            plan[i].1.push(Step::Tag(open.clone()));
        }
    }
}

/// The steps for one photo; `None`: its edit is already right, nothing changes.
fn decide(
    darkroom_open: bool,
    p: &Photo,
    tools: &mut dyn Tools,
    night: crate::nights::Choice,
    aurora_original: &mut bool,
    edit: &mut Option<&'static str>,
) -> Result<Option<Vec<Step>>> {
    // a stitched panorama (US-13) is the stitching's, not an edit of the tool's
    if p.tags.iter().any(|t| *t == format!("{CLASS_TAG}panorama")) {
        return Ok(None);
    }
    let library = LibraryState {
        is_altered: p.altered,
        tags: p.tags.clone(),
        darkroom_open,
    };
    // the sidecar is read only when its history matters; while the darkroom is open it may be
    // stale (journal 2026-11-24)
    let history = if darkroom_open || !p.altered {
        sidecar::History::default()
    } else {
        sidecar::parse(&tools.sidecar_text(p)?)?
    };
    let state = edit_state(&library, &history);
    let tag = |t: String| Step::Tag(t);
    if let Some(report) = state.report() {
        return Ok(Some(vec![Step::Clear, tag(format!("{LEFT_TAG}{report}"))]));
    }
    debug_assert!(matches!(state, EditState::Unedited | EditState::OwnEdit));
    let class = match tools.classify(p)? {
        Class::Day => "day",
        Class::Night => "night",
        Class::Aurora => "aurora",
        Class::Ask(q) => {
            return Ok(Some(vec![
                Step::Clear,
                tag(format!("{OPEN_TAG}{}", q.open_step())),
            ]));
        }
    };
    if class == "aurora" {
        return decide_aurora(p, tools, &state, &history, night, aurora_original, edit);
    }
    let mut steps = vec![Step::Clear, tag(format!("{CLASS_TAG}{class}"))];
    if class == "night" {
        return decide_night(p, tools, &state, &history, steps, edit);
    }

    // US-9: the day edit
    let switches = day_edit::switches(&p.tags);
    if switches.look_conflict {
        steps.push(tag(format!("{OPEN_TAG}{LOOK_CONFLICT}")));
        return Ok(Some(steps));
    }
    let wanted = Wanted::from(switches);
    // the tool's edit of another class (US-26: the owner changed it) is replaced
    if state == EditState::OwnEdit
        && p.tags.iter().any(|t| *t == format!("{CLASS_TAG}day"))
        && day_edit::current(&history) == Some(wanted)
        && !day_edit::lacks_white_balance(&history)
        && !tools.outdated(&history)
    {
        // the edit stays; a look tag that confirms it answers the snow question
        *edit = Some("day");
        let snow = format!("{OPEN_TAG}{SNOW_CHECK_LOOK}");
        if switches.look.is_some() && p.tags.contains(&snow) {
            let keep = p
                .tags
                .iter()
                .filter(|t| (t.starts_with(OPEN_TAG) && **t != snow) || t.starts_with(LEFT_TAG));
            steps.extend(keep.cloned().map(tag));
            return Ok(Some(steps));
        }
        return Ok(None);
    }
    if let Some(why) = tools.edits_blocked()? {
        steps.push(tag(format!("{LEFT_TAG}{why}")));
        return Ok(Some(steps));
    }
    let text = tools.sidecar_text(p)?;
    let solved = tools.day_edit(p, &text, wanted)?;
    let path = tools.write_edit(p, &solved.xmp)?;
    *edit = Some("day");
    steps.insert(1, Step::Apply(path));
    steps.push(tag(edit_tag(&sidecar::parse(&solved.xmp)?)));
    if !solved.reached || tools.clipped_share(p)? > day_edit::CLIP_SHARE {
        steps.push(tag(format!("{OPEN_TAG}{CHECK_EXPOSURE}")));
    }
    if solved.snow && switches.look.is_none() {
        steps.push(tag(format!("{OPEN_TAG}{SNOW_CHECK_LOOK}")));
    }
    Ok(Some(steps))
}

/// The steps for a night photo (US-21): the night edit, unless the tool's night edit is already
/// there or the sky is too bright for it.
fn decide_night(
    p: &Photo,
    tools: &mut dyn Tools,
    state: &EditState,
    history: &sidecar::History,
    mut steps: Vec<Step>,
    edit: &mut Option<&'static str>,
) -> Result<Option<Vec<Step>>> {
    let own_night = history
        .steps
        .iter()
        .any(|s| s.operation == "toneequal" && s.multi_name == "photoflow star punch");
    let was_night = p.tags.iter().any(|t| *t == format!("{CLASS_TAG}night"));
    if *state == EditState::OwnEdit && own_night && was_night && !tools.outdated(history) {
        *edit = Some("night");
        return Ok(None);
    }
    if let Some(why) = tools.edits_blocked()? {
        steps.push(Step::Tag(format!("{LEFT_TAG}{why}")));
        return Ok(Some(steps));
    }
    let text = tools.sidecar_text(p)?;
    let Some(solved) = tools.night_edit(p, &text)? else {
        steps.push(Step::Tag(format!("{OPEN_TAG}{NIGHT_CHECK_LOOK}")));
        return Ok(Some(steps));
    };
    let path = tools.write_edit(p, &solved.xmp)?;
    *edit = Some("night");
    steps.insert(1, Step::Apply(path));
    steps.push(Step::Tag(edit_tag(&sidecar::parse(&solved.xmp)?)));
    if !solved.reached {
        steps.push(Step::Tag(format!("{OPEN_TAG}{CHECK_EXPOSURE}")));
    }
    Ok(Some(steps))
}

/// The steps for an aurora photo (US-10): a comparison duplicate goes once its night is decided,
/// an original gets the aurora edit in its sky colour unless its edit already has it.
fn decide_aurora(
    p: &Photo,
    tools: &mut dyn Tools,
    state: &EditState,
    history: &sidecar::History,
    night: crate::nights::Choice,
    aurora_original: &mut bool,
    edit: &mut Option<&'static str>,
) -> Result<Option<Vec<Step>>> {
    use crate::nights::{self, Choice};
    let _ = history;
    let tag = |t: String| Step::Tag(t);
    let question = format!("{OPEN_TAG}{}", nights::QUESTION);
    let decided = matches!(night, Choice::Chosen(_));
    if p.tags.iter().any(|t| t.starts_with(nights::COMPARISON_TAG)) {
        // a comparison duplicate the owner hasn't changed (a changed one is left alone above)
        return Ok(if decided {
            Some(vec![Step::Remove])
        } else {
            None
        });
    }
    *aurora_original = true;
    let colour = nights::photo_colour(&p.tags, night);
    let sky = format!("{}{}", nights::SKY_TAG, colour.name());
    let mut night_tags = Vec::new();
    if decided {
        night_tags.push(Step::Untag(nights::COMPARED_TAG.to_string()));
    }
    let was_aurora = p.tags.iter().any(|t| *t == format!("{CLASS_TAG}aurora"));
    if *state == EditState::OwnEdit
        && was_aurora
        && p.tags.contains(&sky)
        && !tools.outdated(history)
    {
        // the edit stays; only the night's question may change
        *edit = Some("aurora");
        let mut steps = night_tags;
        if decided {
            steps.push(Step::Untag(question));
        } else {
            steps.push(tag(question));
        }
        return Ok(Some(steps));
    }
    let mut steps = vec![Step::Clear, tag(format!("{CLASS_TAG}aurora"))];
    if let Some(why) = tools.edits_blocked()? {
        steps.push(tag(format!("{LEFT_TAG}{why}")));
        return Ok(Some(steps));
    }
    let text = tools.sidecar_text(p)?;
    let solved = tools.aurora_edit(p, &text, colour)?;
    let path = tools.write_edit(p, &solved.xmp)?;
    *edit = Some("aurora");
    steps.insert(1, Step::Apply(path));
    steps.push(Step::Untag(nights::SKY_TAG.to_string()));
    steps.push(tag(sky));
    steps.push(tag(edit_tag(&sidecar::parse(&solved.xmp)?)));
    steps.extend(night_tags);
    if !decided {
        steps.push(tag(question));
    }
    if !solved.reached {
        steps.push(tag(format!("{OPEN_TAG}{CHECK_EXPOSURE}")));
    }
    Ok(Some(steps))
}

pub fn format_plan(plan: &[(PathBuf, Vec<Step>)]) -> String {
    let mut out = String::new();
    for (raw, steps) in plan {
        for s in steps {
            let raw = raw.display();
            match s {
                Step::Clear => out.push_str(&format!("{raw}\tclear\n")),
                Step::Apply(x) => out.push_str(&format!("{raw}\tapply\t{}\n", x.display())),
                Step::Tag(t) => out.push_str(&format!("{raw}\ttag\t{t}\n")),
                Step::Untag(t) => out.push_str(&format!("{raw}\tuntag\t{t}\n")),
                Step::Duplicate { xmp, tags } => out.push_str(&format!(
                    "{raw}\tduplicate\t{}\t{}\n",
                    xmp.display(),
                    tags.join("\u{1f}")
                )),
                Step::Remove => out.push_str(&format!("{raw}\tremove\n")),
                Step::Import { file, tags } => out.push_str(&format!(
                    "{raw}\timport\t{}\t{}\n",
                    file.display(),
                    tags.join("\u{1f}")
                )),
                Step::Cleanup(dir) => out.push_str(&format!("{raw}\tcleanup\t{}\n", dir.display())),
            }
        }
    }
    out
}

/// `photoflow process <hand-over> <plan>`.
pub fn run(handover: &Path, plan_file: &Path, tools: &mut dyn Tools) -> Result<()> {
    let text = std::fs::read_to_string(handover)
        .with_context(|| format!("cannot read {}", handover.display()))?;
    let h = parse_handover(&text)?;
    let p = plan(&h, tools);
    write_plan(plan_file, &p)
}

/// Writes the plan for photoflow's darktable script, all at once.
pub fn write_plan(plan_file: &Path, p: &[(PathBuf, Vec<Step>)]) -> Result<()> {
    let tmp = plan_file.with_extension("tmp");
    std::fs::write(&tmp, format_plan(p))?;
    std::fs::rename(&tmp, plan_file)?;
    Ok(())
}

/// The tools of a real run: EXIF, darktable-cli, files below `work`.
pub struct RealTools<'a> {
    pub cfg: &'a crate::config::Config,
    pub work: PathBuf,
    dt: Option<crate::darktable::Darktable>,
    check: Option<classify::AuroraCheck>,
    horizon: Option<crate::horizon::Finder>,
    /// Per raw: its skyline and scene ratio, found once for both sky colours (US-10).
    aurora: std::collections::HashMap<PathBuf, (crate::horizon::Skyline, f64)>,
}

impl<'a> RealTools<'a> {
    pub fn new(cfg: &'a crate::config::Config) -> Result<Self> {
        Ok(Self {
            cfg,
            work: cfg.data_dir()?.join("process"),
            dt: None,
            check: None,
            horizon: None,
            aurora: Default::default(),
        })
    }

    fn aurora_check(&mut self) -> Result<&classify::AuroraCheck> {
        if self.check.is_none() {
            let dt = crate::darktable::Darktable::prepare(
                &self.cfg.darktable.cli,
                &self.cfg.darktable_config_dir()?,
                &self.work.join("aurora-check"),
            )?;
            self.check = Some(classify::AuroraCheck::new(
                dt,
                &self.work.join("aurora-renders"),
            )?);
        }
        Ok(self.check.as_ref().unwrap())
    }

    /// The photo's skyline and scene ratio (US-23, US-10).
    fn aurora_scene(&mut self, raw: &Path) -> Result<(crate::horizon::Skyline, f64)> {
        if let Some(v) = self.aurora.get(raw) {
            return Ok(v.clone());
        }
        if self.horizon.is_none() {
            let dt = crate::darktable::Darktable::prepare(
                &self.cfg.darktable.cli,
                &self.cfg.darktable_config_dir()?,
                &self.work.join("horizon"),
            )?;
            self.horizon = Some(crate::horizon::Finder::new(
                dt,
                &self.work.join("horizon-renders"),
                &self.cfg.data_dir()?.join("models"),
            )?);
        }
        let (line, _) = self.horizon.as_ref().unwrap().find(raw)?;
        let ratio = crate::aurora_edit::scene_ratio(&self.aurora_check()?.render(raw)?);
        self.aurora.insert(raw.to_path_buf(), (line.clone(), ratio));
        Ok((line, ratio))
    }

    fn darktable(&mut self) -> Result<&crate::darktable::Darktable> {
        if self.dt.is_none() {
            self.dt = Some(crate::darktable::Darktable::prepare(
                &self.cfg.darktable.cli,
                &self.cfg.darktable_config_dir()?,
                &self.work.join("darktable-cli"),
            )?);
        }
        Ok(self.dt.as_ref().unwrap())
    }

    fn render_edit(&mut self, raw: &Path, xmp: &str) -> Result<crate::aurora::Image> {
        self.render_at(raw, xmp, "day", day_edit::RENDER_SIZE)
    }

    fn render_at(
        &mut self,
        raw: &Path,
        xmp: &str,
        kind: &str,
        size: u32,
    ) -> Result<crate::aurora::Image> {
        let dir = self.work.join("renders");
        std::fs::create_dir_all(&dir)?;
        let name = raw
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let x = dir.join(format!("{name}.{kind}.xmp"));
        let o = dir.join(format!("{name}.{kind}.pfm"));
        std::fs::write(&x, xmp)?;
        self.darktable()?.render(raw, &x, &o, size)?;
        crate::aurora::load_pfm(&o)
    }
}

impl Tools for RealTools<'_> {
    fn progress(&mut self, done: usize, total: usize) {
        crate::progress::report(done, total);
    }

    fn classify(&mut self, p: &Photo) -> Result<Class> {
        let exposure = crate::exif::read(&p.raw)?;
        let answer = classify::answer(&p.tags);
        if classify::needs_check(&exposure, answer) {
            self.aurora_check()?;
        }
        let check = self.check.as_ref();
        classify::classify(&exposure, answer, || {
            check
                .context("no aurora check")
                .and_then(|c| c.render(&p.raw))
        })
    }

    /// The sidecar with the lens correction (US-3): darktable's own from the camera's
    /// correction data for a lens that reports itself, else the owner's lens preset.
    fn sidecar_text(&mut self, p: &Photo) -> Result<String> {
        let text = std::fs::read_to_string(&p.sidecar)
            .with_context(|| format!("cannot read {}", p.sidecar.display()))?;
        let lens = match crate::lens::lens_model(&p.raw)? {
            Some(_) => crate::lens::embedded()?,
            None => crate::lens::preset(&self.cfg.darktable_config_dir()?, crate::lens::PRESET)?,
        };
        crate::lens::with_lens(&text, &lens)
    }

    fn outdated(&mut self, history: &sidecar::History) -> bool {
        !crate::lens::corrected(history)
    }

    fn day_edit(&mut self, p: &Photo, sidecar: &str, wanted: Wanted) -> Result<day_edit::Solved> {
        let raw = p.raw.clone();
        day_edit::solve(sidecar, wanted, |xmp| self.render_edit(&raw, xmp))
    }

    fn night_edit(
        &mut self,
        p: &Photo,
        sidecar: &str,
    ) -> Result<Option<crate::night_edit::Solved>> {
        let raw = p.raw.clone();
        if crate::night_edit::bright_sky(&self.aurora_check()?.render(&raw)?) {
            return Ok(None);
        }
        let (line, _) = self.aurora_scene(&raw)?;
        crate::night_edit::solve(sidecar, &line, &mut |xmp, size| {
            self.render_at(&raw, xmp, "night", size)
        })
        .map(Some)
    }

    fn aurora_edit(
        &mut self,
        p: &Photo,
        sidecar: &str,
        colour: crate::aurora_edit::SkyColour,
    ) -> Result<crate::aurora_edit::Solved> {
        let raw = p.raw.clone();
        let (line, ratio) = self.aurora_scene(&raw)?;
        crate::aurora_edit::solve(
            sidecar,
            colour,
            crate::aurora_edit::sky_target(ratio),
            Some(&line),
            &mut |xmp| self.render_at(&raw, xmp, "aurora", crate::aurora_edit::RENDER_SIZE),
        )
    }

    fn clipped_share(&mut self, p: &Photo) -> Result<f64> {
        let dir = self.work.join("renders");
        std::fs::create_dir_all(&dir)?;
        let name = p
            .raw
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let x = dir.join("clip-check.xmp");
        let o = dir.join(format!("{name}.clip.pfm"));
        std::fs::write(&x, day_edit::CLIP_CHECK_XMP)?;
        self.darktable()?
            .render(&p.raw, &x, &o, crate::aurora::RENDER_SIZE)?;
        Ok(day_edit::clipped_share(&crate::aurora::load_pfm(&o)?))
    }

    fn write_edit(&mut self, p: &Photo, xmp: &str) -> Result<PathBuf> {
        let dir = self.work.join("edits");
        std::fs::create_dir_all(&dir)?;
        let name = p
            .sidecar
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        // photos of the same name in different folders can be handed over together
        let mut h = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(&p.sidecar, &mut h);
        let path = dir.join(format!(
            "{:08x}-{name}",
            std::hash::Hasher::finish(&h) as u32
        ));
        std::fs::write(&path, xmp)?;
        Ok(path)
    }

    fn capture(&mut self, p: &Photo) -> Result<crate::exif::Capture> {
        crate::exif::capture(&p.raw)
    }

    fn edits_blocked(&mut self) -> Result<Option<String>> {
        // the self-test's own darktable: the self-test is what lifts the block
        if std::env::var_os("PHOTOFLOW_SELFTEST_IPC").is_some() {
            return Ok(None);
        }
        let installed = self.darktable()?.version()?;
        let accepted = crate::selftest::accepted_darktable(self.cfg)?;
        Ok(upgrade_block(accepted.as_deref(), &installed).map(str::to_string))
    }
}

/// The report when edits are blocked: the self-test hasn't been accepted with the installed
/// darktable (US-9).
pub fn upgrade_block(accepted: Option<&str>, installed: &str) -> Option<&'static str> {
    (accepted != Some(installed)).then_some("run the self-test after the darktable upgrade")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classify::Question;

    fn photo(raw: &str, altered: bool, tags: &[&str]) -> String {
        format!(
            "photo\t{raw}\t{raw}.xmp\t{}\t{}",
            altered as u8,
            tags.join("\u{1f}")
        )
    }

    /// Tools with a given classification; day edits are built at 0 EV without rendering.
    struct Fake<F: FnMut(&Photo) -> Result<Class>> {
        class: F,
        blocked: Option<String>,
        reached: bool,
        snow: bool,
        /// The photo's sidecar; without one, every photo is freshly imported.
        sidecar: Option<String>,
        /// The progress reported (US-28).
        progress: Vec<(usize, usize)>,
    }

    fn fake<F: FnMut(&Photo) -> Result<Class>>(class: F) -> Fake<F> {
        Fake {
            class,
            blocked: None,
            reached: true,
            snow: false,
            sidecar: None,
            progress: Vec::new(),
        }
    }

    /// An aurora edit without rendering: fixed exposure and white balance, no land.
    fn aurora_solved(
        sidecar: &str,
        colour: crate::aurora_edit::SkyColour,
    ) -> Result<crate::aurora_edit::Solved> {
        let params = crate::aurora_edit::Params {
            ev: 1.0,
            wb: if colour == crate::aurora_edit::SkyColour::NeutralBlue {
                (2.4, 2.0)
            } else {
                (2.6, 2.2)
            },
            land: None,
        };
        Ok(crate::aurora_edit::Solved {
            xmp: crate::aurora_edit::build(sidecar, &params)?,
            params,
            reached: true,
        })
    }

    const IMPORT: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description xmlns:darktable="http://darktable.sf.net/" darktable:history_end="1" darktable:iop_order_version="4">
<darktable:history><rdf:Seq>
<rdf:li darktable:num="0" darktable:operation="exposure" darktable:enabled="1" darktable:modversion="7" darktable:params="00000000000000000000003f0000000000000000" darktable:multi_name="" darktable:multi_priority="0" darktable:blendop_version="14" darktable:blendop_params="00"/>
</rdf:Seq></darktable:history></rdf:Description></rdf:RDF></x:xmpmeta>"#;

    impl<F: FnMut(&Photo) -> Result<Class>> Tools for Fake<F> {
        fn classify(&mut self, p: &Photo) -> Result<Class> {
            (self.class)(p)
        }
        fn sidecar_text(&mut self, _: &Photo) -> Result<String> {
            Ok(self.sidecar.clone().unwrap_or_else(|| IMPORT.to_string()))
        }
        fn day_edit(
            &mut self,
            _: &Photo,
            sidecar: &str,
            wanted: Wanted,
        ) -> Result<day_edit::Solved> {
            Ok(day_edit::Solved {
                xmp: day_edit::build(sidecar, wanted, 0.0)?,
                ev: 0.0,
                reached: self.reached,
                snow: self.snow,
            })
        }
        fn clipped_share(&mut self, _: &Photo) -> Result<f64> {
            Ok(if self.reached { 0.0 } else { 0.01 })
        }
        /// Night photos count as having a bright sky: no night edit without rendering.
        fn night_edit(&mut self, _: &Photo, _: &str) -> Result<Option<crate::night_edit::Solved>> {
            Ok(None)
        }
        fn aurora_edit(
            &mut self,
            _: &Photo,
            sidecar: &str,
            colour: crate::aurora_edit::SkyColour,
        ) -> Result<crate::aurora_edit::Solved> {
            aurora_solved(sidecar, colour)
        }
        fn write_edit(&mut self, p: &Photo, _: &str) -> Result<PathBuf> {
            Ok(p.raw.with_extension("edit.xmp"))
        }
        fn edits_blocked(&mut self) -> Result<Option<String>> {
            Ok(self.blocked.clone())
        }
        fn capture(&mut self, _: &Photo) -> Result<crate::exif::Capture> {
            bail!("no capture time")
        }
        fn progress(&mut self, done: usize, total: usize) {
            self.progress.push((done, total));
        }
    }

    #[test]
    fn each_photo_is_a_step_and_the_photos_together_the_last() {
        let text = format!(
            "darkroom\t0\n{}\n{}\n{}\n",
            photo("/p/a.ARW", false, &[]),
            photo("/p/b.ARW", false, &[]),
            photo("/p/c.ARW", false, &[])
        );
        let mut t = fake(|_: &Photo| Ok(Class::Night));
        plan(&parse_handover(&text).unwrap(), &mut t);
        assert_eq!(t.progress, vec![(0, 4), (1, 4), (2, 4), (3, 4)]);
    }

    fn tags_of(steps: &[Step]) -> Vec<String> {
        steps
            .iter()
            .filter_map(|s| match s {
                Step::Tag(t) if !t.starts_with(crate::edit_state::EDIT_TAG_PREFIX) => {
                    Some(t.clone())
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn handover_is_read() {
        let text = format!(
            "darkroom\t0\n{}\n{}\n",
            photo("/p/a.ARW", false, &[]),
            photo("/p/b.ARW", true, &["x|y", "darktable|changed"])
        );
        let h = parse_handover(&text).unwrap();
        assert!(!h.darkroom_open);
        assert_eq!(h.photos.len(), 2);
        assert_eq!(h.photos[1].tags, vec!["x|y", "darktable|changed"]);
        assert_eq!(h.photos[1].sidecar, PathBuf::from("/p/b.ARW.xmp"));
        assert!(parse_handover("photo\tx\n").is_err());
    }

    #[test]
    fn every_handed_over_photo_gets_a_plan_and_only_those() {
        let text = format!(
            "darkroom\t0\n{}\n{}\n",
            photo("/p/a.ARW", false, &[]),
            photo("/p/b.ARW", false, &[])
        );
        let h = parse_handover(&text).unwrap();
        let p = plan(
            &h,
            &mut fake(|ph: &Photo| {
                Ok(if ph.raw.ends_with("a.ARW") {
                    Class::Night
                } else {
                    Class::Ask(Question::Class)
                })
            }),
        );
        assert_eq!(
            format_plan(&p),
            "/p/a.ARW.xmp\tclear\n/p/a.ARW.xmp\ttag\tphotoflow|class|night\n\
             /p/a.ARW.xmp\ttag\tphotoflow|open|night: check look\n\
             /p/b.ARW.xmp\tclear\n/p/b.ARW.xmp\ttag\tphotoflow|open|choose a photo classification\n"
        );
    }

    fn wished(raw: &str, altered: bool, tags: &[&str], wishes: &[&str]) -> Handover {
        let line = format!("{}\t{}", photo(raw, altered, tags), wishes.join("\u{1f}"));
        parse_handover(&format!("darkroom\t0\n{line}\n")).unwrap()
    }

    #[test]
    fn a_wish_is_set_once_the_edit_has_it() {
        let h = wished(
            "/p/a.ARW",
            false,
            &["photoflow|look|agx"],
            &["photoflow|look|sigmoid"],
        );
        let p = plan(&h, &mut fake(|_: &Photo| Ok(Class::Day)));
        let steps = &p[0].1;
        assert!(steps.iter().any(|s| matches!(s, Step::Apply(_))));
        let at = |want: &Step| steps.iter().position(|s| s == want);
        let untag = at(&Step::Untag("photoflow|look|".into())).expect("the old look goes");
        let tag = at(&Step::Tag("photoflow|look|sigmoid".into())).expect("the new look");
        assert!(untag < tag);
    }

    /// The tool's aurora edit of a photo, as the tags of its earlier run say (US-26).
    fn tool_aurora(extra: &[&str]) -> (String, Handover) {
        let xmp = aurora_solved(IMPORT, crate::aurora_edit::SkyColour::NeutralBlue)
            .unwrap()
            .xmp;
        let fp = edit_tag(&sidecar::parse(&xmp).unwrap());
        let mut tags = vec!["photoflow|class|aurora", "photoflow|sky|neutral blue", &fp];
        tags.extend(extra);
        let text = format!("darkroom\t0\n{}\n", photo("/p/a.ARW", true, &tags));
        (xmp, parse_handover(&text).unwrap())
    }

    #[test]
    fn the_tools_edit_of_another_class_is_replaced() {
        // the same class: the edit stays
        let (xmp, h) = tool_aurora(&[]);
        let mut t = fake(|_: &Photo| Ok(Class::Aurora));
        t.sidecar = Some(xmp.clone());
        assert!(
            !plan(&h, &mut t)[0]
                .1
                .iter()
                .any(|s| matches!(s, Step::Apply(_)))
        );
        // the owner chose day: a day edit in its place
        let mut t = fake(|_: &Photo| Ok(Class::Day));
        t.sidecar = Some(xmp.clone());
        let steps = &plan(&h, &mut t)[0].1;
        assert!(steps.iter().any(|s| matches!(s, Step::Apply(_))));
        assert!(tags_of(steps).contains(&"photoflow|class|day".to_string()));
        // also when the aurora edit's look (sigmoid) is the day look asked for
        let (xmp, h) = tool_aurora(&["photoflow|look|sigmoid"]);
        let mut t = fake(|_: &Photo| Ok(Class::Day));
        t.sidecar = Some(xmp);
        assert!(
            plan(&h, &mut t)[0]
                .1
                .iter()
                .any(|s| matches!(s, Step::Apply(_)))
        );
    }

    #[test]
    fn a_wish_on_a_photo_edited_by_hand_is_not_set() {
        let h = wished(
            "/p/a.ARW",
            true,
            &["photoflow|look|agx"],
            &["photoflow|look|sigmoid"],
        );
        let p = plan(&h, &mut fake(|_: &Photo| Ok(Class::Day)));
        assert_eq!(tags_of(&p[0].1), vec![format!("{LEFT_TAG}edited by hand")]);
        assert!(!p[0].1.iter().any(|s| matches!(s, Step::Untag(_))));
    }

    #[test]
    fn a_wish_the_edit_doesnt_use_is_not_set() {
        // the day look on an aurora photo, the sky colour on a day photo
        let h = wished("/p/a.ARW", false, &[], &["photoflow|look|sigmoid"]);
        let p = plan(&h, &mut fake(|_: &Photo| Ok(Class::Aurora)));
        assert!(
            !tags_of(&p[0].1)
                .iter()
                .any(|t| t.starts_with(day_edit::LOOK_TAG))
        );
        let h = wished("/p/a.ARW", false, &[], &["photoflow|sky colour|violet"]);
        let p = plan(&h, &mut fake(|_: &Photo| Ok(Class::Day)));
        assert!(
            !tags_of(&p[0].1)
                .iter()
                .any(|t| t.starts_with(crate::nights::SKY_COLOUR_TAG))
        );
        // the sky colour on an aurora photo is
        let p = plan(&h, &mut fake(|_: &Photo| Ok(Class::Aurora)));
        assert!(tags_of(&p[0].1).contains(&"photoflow|sky colour|violet".to_string()));
        assert!(tags_of(&p[0].1).contains(&"photoflow|sky|blue-violet".to_string()));
    }

    /// Aurora photos taken a minute apart on one night (file names "/n/<minute>.ARW").
    struct Night {
        /// The sidecar text per photo (an import, or the tool's edit).
        sidecars: std::collections::HashMap<PathBuf, String>,
        solved: Vec<(PathBuf, crate::aurora_edit::SkyColour)>,
    }

    impl Tools for Night {
        fn classify(&mut self, _: &Photo) -> Result<Class> {
            Ok(Class::Aurora)
        }
        fn sidecar_text(&mut self, p: &Photo) -> Result<String> {
            Ok(self
                .sidecars
                .get(&p.sidecar)
                .cloned()
                .unwrap_or_else(|| AURORA_IMPORT.to_string()))
        }
        fn day_edit(&mut self, _: &Photo, _: &str, _: Wanted) -> Result<day_edit::Solved> {
            unreachable!()
        }
        fn clipped_share(&mut self, _: &Photo) -> Result<f64> {
            unreachable!()
        }
        fn night_edit(&mut self, _: &Photo, _: &str) -> Result<Option<crate::night_edit::Solved>> {
            unreachable!()
        }
        fn aurora_edit(
            &mut self,
            p: &Photo,
            sidecar: &str,
            colour: crate::aurora_edit::SkyColour,
        ) -> Result<crate::aurora_edit::Solved> {
            self.solved.push((p.sidecar.clone(), colour));
            aurora_solved(sidecar, colour)
        }
        fn write_edit(&mut self, p: &Photo, _: &str) -> Result<PathBuf> {
            Ok(p.sidecar.with_extension("edit.xmp"))
        }
        fn capture(&mut self, p: &Photo) -> Result<crate::exif::Capture> {
            let minute: f64 = p.raw.file_stem().unwrap().to_str().unwrap().parse()?;
            Ok(crate::exif::Capture {
                time: 86400.0 * 20000.0 + 22.0 * 3600.0 + 60.0 * minute,
                focal_mm: Some(14.0 + minute), // no panorama proposals
            })
        }
        fn edits_blocked(&mut self) -> Result<Option<String>> {
            Ok(None)
        }
    }

    const AURORA_IMPORT: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description xmlns:darktable="http://darktable.sf.net/" darktable:history_end="1" darktable:iop_order_version="4">
<darktable:history><rdf:Seq>
<rdf:li darktable:num="0" darktable:operation="temperature" darktable:enabled="1" darktable:modversion="4" darktable:params="0000004000000040000000400000000004000000" darktable:multi_name="" darktable:multi_priority="0"/>
</rdf:Seq></darktable:history></rdf:Description></rdf:RDF></x:xmpmeta>"#;

    fn night_handover(photos: &[(&str, bool, Vec<String>)]) -> Handover {
        let lines: Vec<String> = photos
            .iter()
            .map(|(raw, altered, tags)| {
                let t: Vec<&str> = tags.iter().map(String::as_str).collect();
                photo(raw, *altered, &t)
            })
            .collect();
        parse_handover(&format!("darkroom\t0\n{}\n", lines.join("\n"))).unwrap()
    }

    fn step_tags(steps: &[Step]) -> Vec<&str> {
        steps
            .iter()
            .filter_map(|s| match s {
                Step::Tag(t) => Some(t.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn an_undecided_night_gets_neutral_blue_a_question_and_comparisons() {
        let h = night_handover(&[
            ("/n/1.ARW", false, vec![]),
            ("/n/2.ARW", false, vec![]),
            ("/n/3.ARW", false, vec![]),
            ("/n/4.ARW", false, vec![]),
            ("/n/5.ARW", false, vec![]),
        ]);
        let mut tools = Night {
            sidecars: Default::default(),
            solved: Vec::new(),
        };
        let p = plan(&h, &mut tools);
        for (_, steps) in &p {
            let t = step_tags(steps);
            assert!(t.contains(&"photoflow|class|aurora"));
            assert!(t.contains(&"photoflow|sky|neutral blue"));
            assert!(t.contains(&"photoflow|open|sky colour: neutral or violet?"));
            assert!(steps.iter().any(|s| matches!(s, Step::Apply(_))));
        }
        let dup: Vec<usize> = p
            .iter()
            .enumerate()
            .filter(|(_, (_, s))| s.iter().any(|s| matches!(s, Step::Duplicate { .. })))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(dup, vec![0, 2, 4]);
        let Some(Step::Duplicate { tags, .. }) =
            p[2].1.iter().find(|s| matches!(s, Step::Duplicate { .. }))
        else {
            unreachable!()
        };
        assert!(tags.contains(&"photoflow|comparison|blue-violet".to_string()));
        assert!(
            tags.iter()
                .any(|t| t.starts_with(crate::edit_state::EDIT_TAG_PREFIX))
        );
        assert!(step_tags(&p[2].1).contains(&"photoflow|compared"));
    }

    #[test]
    fn choosing_the_nights_colour_redoes_the_edits_and_removes_unchanged_comparisons() {
        use crate::aurora_edit::SkyColour;
        // the tool's earlier run: neutral edits, a comparison duplicate of photo 1
        let neutral = aurora_solved(AURORA_IMPORT, SkyColour::NeutralBlue)
            .unwrap()
            .xmp;
        let violet = aurora_solved(AURORA_IMPORT, SkyColour::BlueViolet)
            .unwrap()
            .xmp;
        let fp = |x: &str| edit_tag(&sidecar::parse(x).unwrap());
        let own = |extra: &[&str]| {
            let mut t = vec![
                "photoflow|class|aurora".to_string(),
                "photoflow|sky|neutral blue".to_string(),
                "photoflow|open|sky colour: neutral or violet?".to_string(),
                fp(&neutral),
            ];
            t.extend(extra.iter().map(|s| s.to_string()));
            t
        };
        let dup_tags = vec![
            "photoflow|class|aurora".to_string(),
            "photoflow|sky|blue-violet".to_string(),
            "photoflow|comparison|blue-violet".to_string(),
            fp(&violet),
        ];
        let mut h = night_handover(&[
            (
                "/n/1.ARW",
                true,
                own(&["photoflow|compared", "photoflow|night colour|violet"]),
            ),
            ("/n/2.ARW", true, own(&[])),
        ]);
        // darktable's duplicate: the same raw, its own sidecar
        h.photos.push(Photo {
            raw: PathBuf::from("/n/1.ARW"),
            sidecar: PathBuf::from("/n/1_01.ARW.xmp"),
            altered: true,
            tags: dup_tags,
            wishes: Vec::new(),
        });
        let mut sidecars = std::collections::HashMap::new();
        sidecars.insert(PathBuf::from("/n/1.ARW.xmp"), neutral.clone());
        sidecars.insert(PathBuf::from("/n/2.ARW.xmp"), neutral.clone());
        sidecars.insert(PathBuf::from("/n/1_01.ARW.xmp"), violet.clone());
        let mut tools = Night {
            sidecars,
            solved: Vec::new(),
        };
        let p = plan(&h, &mut tools);
        for (_, steps) in &p[..2] {
            assert!(step_tags(steps).contains(&"photoflow|sky|blue-violet"));
            assert!(!step_tags(steps).contains(&"photoflow|open|sky colour: neutral or violet?"));
            assert!(steps.contains(&Step::Clear)); // the question goes with the other open steps
        }
        assert_eq!(p[2].1, vec![Step::Remove]);
        assert!(
            tools
                .solved
                .iter()
                .all(|(_, c)| *c == SkyColour::BlueViolet)
        );
        assert!(
            !p.iter()
                .any(|(_, s)| s.iter().any(|s| matches!(s, Step::Duplicate { .. })))
        );
    }

    #[test]
    fn a_nights_colour_on_a_photo_not_handed_over_still_holds() {
        use crate::aurora_edit::SkyColour;
        // "process again" on photo 1: the night's colour sits on photo 2, which stays out
        let text = format!(
            "darkroom\t0\n{}\nnight colour\t/n/2.ARW\tphotoflow|class|aurora\x1fphotoflow|night colour|violet\nnight colour\t/n/900.ARW\tphotoflow|night colour|neutral\n",
            photo("/n/1.ARW", false, &[])
        );
        let h = parse_handover(&text).unwrap();
        assert_eq!(h.night_colours.len(), 2);
        let mut tools = Night {
            sidecars: Default::default(),
            solved: Vec::new(),
        };
        let p = plan(&h, &mut tools);
        assert_eq!(p.len(), 1);
        let t = step_tags(&p[0].1);
        assert!(t.contains(&"photoflow|sky|blue-violet"), "{t:?}");
        assert!(!t.contains(&"photoflow|open|sky colour: neutral or violet?"));
        assert!(!p[0].1.iter().any(|s| matches!(s, Step::Duplicate { .. })));
        assert_eq!(
            tools.solved,
            vec![(PathBuf::from("/n/1.ARW.xmp"), SkyColour::BlueViolet)]
        );
    }

    #[test]
    fn a_photo_already_in_its_colour_isnt_edited_again() {
        use crate::aurora_edit::SkyColour;
        let neutral = aurora_solved(AURORA_IMPORT, SkyColour::NeutralBlue)
            .unwrap()
            .xmp;
        let tags = vec![
            "photoflow|class|aurora".to_string(),
            "photoflow|sky|neutral blue".to_string(),
            "photoflow|compared".to_string(),
            "photoflow|open|sky colour: neutral or violet?".to_string(),
            edit_tag(&sidecar::parse(&neutral).unwrap()),
        ];
        let h = night_handover(&[("/n/1.ARW", true, tags)]);
        let mut sidecars = std::collections::HashMap::new();
        sidecars.insert(PathBuf::from("/n/1.ARW.xmp"), neutral);
        let mut tools = Night {
            sidecars,
            solved: Vec::new(),
        };
        let p = plan(&h, &mut tools);
        assert!(tools.solved.is_empty());
        assert!(
            !p[0]
                .1
                .iter()
                .any(|s| matches!(s, Step::Apply(_) | Step::Duplicate { .. }))
        );
    }

    #[test]
    fn a_day_photo_gets_its_edit_applied_and_tagged() {
        let text = format!("darkroom\t0\n{}\n", photo("/p/a.ARW", false, &[]));
        let p = plan(
            &parse_handover(&text).unwrap(),
            &mut fake(|_: &Photo| Ok(Class::Day)),
        );
        let steps = &p[0].1;
        assert_eq!(steps[0], Step::Clear);
        assert_eq!(steps[1], Step::Apply(PathBuf::from("/p/a.edit.xmp")));
        assert!(
            steps
                .iter()
                .any(|s| matches!(s, Step::Tag(t) if t.starts_with("photoflow|edit|")))
        );
        assert_eq!(tags_of(steps), vec!["photoflow|class|day"]);
    }

    #[test]
    fn uncertain_day_photos_are_flagged() {
        let text = format!(
            "darkroom\t0\n{}\n{}\n",
            photo("/p/a.ARW", false, &[]),
            photo("/p/b.ARW", false, &["photoflow|look|agx"])
        );
        let mut t = fake(|_: &Photo| Ok(Class::Day));
        t.reached = false;
        t.snow = true;
        let p = plan(&parse_handover(&text).unwrap(), &mut t);
        assert_eq!(
            tags_of(&p[0].1),
            vec![
                "photoflow|class|day",
                "photoflow|open|check exposure",
                "photoflow|open|snow: check look"
            ]
        );
        // a look chosen: no snow question
        assert_eq!(
            tags_of(&p[1].1),
            vec!["photoflow|class|day", "photoflow|open|check exposure"]
        );
    }

    #[test]
    fn a_look_tag_confirming_the_edit_answers_the_snow_question_only() {
        // a photo the tool edited in AgX, with the snow question and another open step
        let edited = day_edit::build(
            IMPORT,
            Wanted {
                look: day_edit::Look::Agx,
                dehaze: false,
            },
            0.0,
        )
        .unwrap();
        let fp = edit_tag(&sidecar::parse(&edited).unwrap());
        struct Edited(String);
        impl Tools for Edited {
            fn classify(&mut self, _: &Photo) -> Result<Class> {
                Ok(Class::Day)
            }
            fn sidecar_text(&mut self, _: &Photo) -> Result<String> {
                Ok(self.0.clone())
            }
            fn day_edit(&mut self, _: &Photo, _: &str, _: Wanted) -> Result<day_edit::Solved> {
                panic!("re-edited")
            }
            fn clipped_share(&mut self, _: &Photo) -> Result<f64> {
                panic!("re-edited")
            }
            fn write_edit(&mut self, _: &Photo, _: &str) -> Result<PathBuf> {
                panic!("re-edited")
            }
            fn night_edit(
                &mut self,
                _: &Photo,
                _: &str,
            ) -> Result<Option<crate::night_edit::Solved>> {
                unreachable!()
            }
            fn aurora_edit(
                &mut self,
                _: &Photo,
                _: &str,
                _: crate::aurora_edit::SkyColour,
            ) -> Result<crate::aurora_edit::Solved> {
                unreachable!()
            }
            fn capture(&mut self, _: &Photo) -> Result<crate::exif::Capture> {
                bail!("no capture time")
            }
            fn edits_blocked(&mut self) -> Result<Option<String>> {
                Ok(None)
            }
        }
        let tags = [
            "photoflow|class|day",
            fp.as_str(),
            "photoflow|open|snow: check look",
            "photoflow|open|other",
        ];
        let text = format!(
            "darkroom\t0\n{}\n{}\n",
            photo("/p/a.ARW", true, &tags),
            photo(
                "/p/b.ARW",
                true,
                &[tags.as_slice(), &["photoflow|look|agx"]].concat()
            )
        );
        let p = plan(&parse_handover(&text).unwrap(), &mut Edited(edited));
        assert!(p[0].1.is_empty(), "nothing changed, nothing to do");
        assert_eq!(
            tags_of(&p[1].1),
            vec!["photoflow|class|day", "photoflow|open|other"]
        );
    }

    #[test]
    fn contradictory_look_tags_are_a_question_and_nothing_is_edited() {
        let text = format!(
            "darkroom\t0\n{}\n",
            photo(
                "/p/a.ARW",
                false,
                &["photoflow|look|agx", "photoflow|look|sigmoid"]
            )
        );
        let p = plan(
            &parse_handover(&text).unwrap(),
            &mut fake(|_: &Photo| Ok(Class::Day)),
        );
        assert!(!p[0].1.iter().any(|s| matches!(s, Step::Apply(_))));
        assert_eq!(
            tags_of(&p[0].1),
            vec![
                "photoflow|class|day",
                "photoflow|open|look: agx or sigmoid?"
            ]
        );
    }

    #[test]
    fn after_a_darktable_upgrade_nothing_is_edited() {
        assert_eq!(
            upgrade_block(Some("darktable 5.6.1"), "darktable 5.6.1"),
            None
        );
        assert!(upgrade_block(Some("darktable 5.6.1"), "darktable 5.8.0").is_some());
        assert!(upgrade_block(None, "darktable 5.6.1").is_some());
        let text = format!("darkroom\t0\n{}\n", photo("/p/a.ARW", false, &[]));
        let mut t = fake(|_: &Photo| Ok(Class::Day));
        t.blocked = Some("run the self-test after the darktable upgrade".into());
        let p = plan(&parse_handover(&text).unwrap(), &mut t);
        assert!(!p[0].1.iter().any(|s| matches!(s, Step::Apply(_))));
        assert_eq!(
            tags_of(&p[0].1),
            vec![
                "photoflow|class|day",
                "photoflow|left alone|run the self-test after the darktable upgrade"
            ]
        );
    }

    #[test]
    fn photos_in_quick_succession_are_proposed_as_a_panorama_set() {
        struct Timed;
        impl Tools for Timed {
            fn classify(&mut self, _: &Photo) -> Result<Class> {
                Ok(Class::Night)
            }
            fn sidecar_text(&mut self, _: &Photo) -> Result<String> {
                Ok(IMPORT.to_string())
            }
            fn day_edit(&mut self, _: &Photo, _: &str, _: Wanted) -> Result<day_edit::Solved> {
                unreachable!()
            }
            fn clipped_share(&mut self, _: &Photo) -> Result<f64> {
                unreachable!()
            }
            fn write_edit(&mut self, _: &Photo, _: &str) -> Result<PathBuf> {
                unreachable!()
            }
            fn edits_blocked(&mut self) -> Result<Option<String>> {
                Ok(None)
            }
            fn night_edit(
                &mut self,
                _: &Photo,
                _: &str,
            ) -> Result<Option<crate::night_edit::Solved>> {
                Ok(None) // no night edit without rendering
            }
            fn aurora_edit(
                &mut self,
                _: &Photo,
                _: &str,
                _: crate::aurora_edit::SkyColour,
            ) -> Result<crate::aurora_edit::Solved> {
                unreachable!()
            }
            fn capture(&mut self, p: &Photo) -> Result<crate::exif::Capture> {
                let t = match p.raw.file_stem().unwrap().to_str().unwrap() {
                    "a" => 0.0,
                    "b" => 5.0,
                    "c" => 9.0,
                    _ => 100.0,
                };
                Ok(crate::exif::Capture {
                    time: t,
                    focal_mm: Some(12.0),
                })
            }
        }
        let text = format!(
            "darkroom\t0\n{}\n{}\n{}\n{}\n",
            photo("/p/a.ARW", false, &[]),
            photo("/p/b.ARW", false, &[]),
            photo("/p/c.ARW", false, &["photoflow|not a panorama"]),
            photo("/p/d.ARW", false, &[])
        );
        let p = plan(&parse_handover(&text).unwrap(), &mut Timed);
        let has = |i: usize, t: &str| p[i].1.contains(&Step::Tag(t.to_string()));
        assert!(has(0, "photoflow|panorama proposal|a") && has(1, "photoflow|panorama proposal|a"));
        assert!(has(0, "photoflow|open|panorama sets to confirm"));
        assert!(
            !p[2]
                .1
                .iter()
                .any(|s| matches!(s, Step::Tag(t) if t.contains("panorama")))
        );
        assert!(
            !p[3]
                .1
                .iter()
                .any(|s| matches!(s, Step::Tag(t) if t.contains("panorama")))
        );
        // earlier proposals are replaced, the rejected photo's tags aren't touched
        assert!(
            p[3].1
                .contains(&Step::Untag("photoflow|panorama proposal|".into()))
        );
        assert!(!p[2].1.iter().any(|s| matches!(s, Step::Untag(_))));
    }

    #[test]
    fn darkroom_open_leaves_everything_alone_unread() {
        let text = format!("darkroom\t1\n{}\n", photo("/nowhere/a.ARW", true, &[]));
        let p = plan(
            &parse_handover(&text).unwrap(),
            &mut fake(|_: &Photo| -> Result<Class> {
                panic!("classified a photo while the darkroom was open")
            }),
        );
        assert_eq!(
            p[0].1,
            vec![
                Step::Clear,
                Step::Tag("photoflow|left alone|darkroom is open".into())
            ]
        );
    }

    #[test]
    fn a_photo_that_fails_is_reported_and_the_others_go_on() {
        let text = format!(
            "darkroom\t0\n{}\n{}\n",
            photo("/p/bad.ARW", false, &[]),
            photo("/p/good.ARW", false, &[])
        );
        let p = plan(
            &parse_handover(&text).unwrap(),
            &mut fake(|ph: &Photo| {
                if ph.raw.ends_with("bad.ARW") {
                    bail!("no EXIF")
                }
                Ok(Class::Night)
            }),
        );
        assert_eq!(
            p[0].1[1],
            Step::Tag("photoflow|left alone|could not be processed".into())
        );
        assert_eq!(p[1].1[1], Step::Tag("photoflow|class|night".into()));
    }
}
