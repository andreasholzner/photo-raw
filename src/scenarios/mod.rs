//! The executable scenarios in `features/` (ADR-0006): step code and runner.
//!
//! The same steps run against two drivers: a simulated darktable (the normal tests) and the real
//! darktable application (the self-test, US-20), which decides what the `@darktable` scenarios
//! are checked against. The `@darktable-cli` scenarios render real photos of the reference set
//! with darktable-cli and run only in the self-test. The feature files are built into the binary, so the self-test needs no
//! source checkout.

pub mod app;
pub mod sim;

use crate::classify::{self, AuroraCheck, Class};
use crate::edit_state::EditState;
use crate::exif::Exposure;
use crate::locate::locate;
use crate::scene::{self, Scene};
use anyhow::Result;
use cucumber::gherkin;
use cucumber::writer::Stats as _;
use cucumber::{World, given, then, when};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The feature files, by file name.
pub const FEATURES: &[(&str, &str)] = &[
    (
        "us-03-modern-base-pipeline.feature",
        include_str!("../../features/us-03-modern-base-pipeline.feature"),
    ),
    (
        "us-07-classify-day-night-and-aurora.feature",
        include_str!("../../features/us-07-classify-day-night-and-aurora.feature"),
    ),
    (
        "us-08-only-touch-what-was-handed-over.feature",
        include_str!("../../features/us-08-only-touch-what-was-handed-over.feature"),
    ),
    (
        "us-09-day-auto-edit.feature",
        include_str!("../../features/us-09-day-auto-edit.feature"),
    ),
    (
        "us-10-aurora-auto-edit.feature",
        include_str!("../../features/us-10-aurora-auto-edit.feature"),
    ),
    (
        "us-12-panorama-sets.feature",
        include_str!("../../features/us-12-panorama-sets.feature"),
    ),
    (
        "us-13-stitch-panoramas.feature",
        include_str!("../../features/us-13-stitch-panoramas.feature"),
    ),
    (
        "us-14-to-do-panel-in-darktable.feature",
        include_str!("../../features/us-14-to-do-panel-in-darktable.feature"),
    ),
    (
        "us-15-status-across-the-collection.feature",
        include_str!("../../features/us-15-status-across-the-collection.feature"),
    ),
    (
        "us-25-status-in-the-terminal.feature",
        include_str!("../../features/us-25-status-in-the-terminal.feature"),
    ),
    (
        "us-16-optional-export-step.feature",
        include_str!("../../features/us-16-optional-export-step.feature"),
    ),
    (
        "us-17-installation-on-the-owners-machine.feature",
        include_str!("../../features/us-17-installation-on-the-owners-machine.feature"),
    ),
    (
        "us-21-night-auto-edit.feature",
        include_str!("../../features/us-21-night-auto-edit.feature"),
    ),
    (
        "us-23-horizon-line-per-photo.feature",
        include_str!("../../features/us-23-horizon-line-per-photo.feature"),
    ),
    (
        "us-26-override-the-classification.feature",
        include_str!("../../features/us-26-override-the-classification.feature"),
    ),
];

/// A change the owner makes in the darkroom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Exposure,
    ModuleOn,
    ModuleOff,
    Mask,
    /// Only opening the photo, no change.
    Nothing,
}

/// What the US-8 steps do with darktable; one photo under test per scenario.
pub trait Driver: Send {
    /// A freshly imported photo.
    fn unedited(&mut self) -> Result<()>;
    /// The tool hands its edit to the photo and tags it with the fingerprint.
    fn tool_edit(&mut self) -> Result<()>;
    /// Opens the photo in the darkroom (if it isn't yet) and makes the change there.
    fn change_in_darkroom(&mut self, change: Change) -> Result<()>;
    fn undo(&mut self) -> Result<()>;
    fn leave_darkroom(&mut self) -> Result<()>;
    fn apply_style_in_lighttable(&mut self) -> Result<()>;
    fn compress_history(&mut self) -> Result<()>;
    fn open_other_photo_in_darkroom(&mut self) -> Result<()>;
    /// What the tool decides about the photo, from what darktable reports.
    fn edit_state(&mut self) -> Result<EditState>;

    /// Imports a new folder of `n` photos; the tool processes newly imported photos.
    fn import_new_folder(&mut self, n: usize) -> Result<Vec<PathBuf>>;
    /// A folder of `n` photos imported earlier, without the tool.
    fn old_folder(&mut self, n: usize) -> Result<Vec<PathBuf>>;
    /// The owner starts the tool on these photos.
    fn start_tool_on(&mut self, photos: &[PathBuf]) -> Result<()>;
    /// Every photo in the library the tool has processed (it carries the tool's class, open-step
    /// or report tags).
    fn processed(&mut self) -> Result<Vec<PathBuf>>;
    // US-12
    /// Selects these photos in the lighttable.
    fn select(&mut self, photos: &[PathBuf]) -> Result<()>;
    fn selection(&mut self) -> Result<Vec<PathBuf>>;
    /// A panorama action of photoflow's script: "mark", "confirm", "reject" (on the selection),
    /// "choose:<proposal tag>".
    fn pano(&mut self, action: &str) -> Result<()>;
    fn tags_of(&mut self, photo: &Path) -> Result<Vec<String>>;
    /// Attaches a tag to one of the scenario's photos.
    fn tag_photo(&mut self, photo: &Path, tag: &str) -> Result<()>;
    /// The photo under test's rating and red colour label; sets them first when given.
    fn meta(&mut self, set: Option<(u8, bool)>) -> Result<(u8, bool)>;
    /// Points photoflow's darktable script at a configuration with this cut-off date
    /// (`leave_out_before`), or back at the normal one (US-25; only against darktable).
    fn cutoff(&mut self, date: Option<&str>) -> Result<()>;
    /// darktable's configuration directory, with its library (US-25; only against darktable).
    fn darktable_config(&self) -> Result<PathBuf>;
    // US-14
    /// A command of the to-do panel, as photoflow's script carries it out: "show <photo>",
    /// "choose <step>", "press <button>", "summary", "started" (only against darktable).
    fn todo(&mut self, action: &str, arg: &str) -> Result<String>;
    // US-16
    /// Exporting, as photoflow's script and darktable do it (only against darktable): "button
    /// <label>" presses the panel's button for the selected photos and waits for the export;
    /// "manual <preset>" exports them with darktable's export module and waits for the script's
    /// check; "last" (the button's last export: "<raw>\t<preset>\t<style>\t<file>" lines),
    /// "warnings" ("<count>\t<last message>"), "style" (the export module's style).
    fn export(&mut self, action: &str, arg: &str) -> Result<String>;
    // US-17
    /// What darktable got from photoflow setup: "styles" (all style names, separated by \x1f),
    /// "before" (the styles before the script imported photoflow's), "imported", "program" (the
    /// program the script runs) (only against darktable).
    fn installed(&mut self, what: &str) -> Result<String>;
    /// Fingerprints of the photos' edits (their sidecars, as darktable writes them) and their tags.
    fn edits(&mut self, photos: &[PathBuf]) -> Result<Vec<(String, Vec<String>)>>;

    // US-9: on the photo under test (only against the darktable application)
    /// A freshly imported copy of a photo of the reference set.
    fn unedited_from(&mut self, file: &str, year: u16) -> Result<()>;
    fn current_photo(&self) -> Result<PathBuf>;
    /// The sidecar of a fresh copy of the photo under test after switching the lens correction
    /// on in the darkroom: what darktable sets for its lens by itself.
    fn darktable_lens(&mut self) -> Result<String>;
    /// US-13: copies of these photos of the reference set's `year` in a new folder, imported
    /// without the tool.
    fn folder_from(&mut self, files: &[&str], year: u16) -> Result<Vec<PathBuf>>;
    /// Makes `photo` the photo under test.
    fn use_photo(&mut self, photo: &Path) -> Result<()>;
    /// The tool's work folders for stitching that are still there.
    fn stitch_folders(&self) -> Result<Vec<PathBuf>>;
    fn tag(&mut self, tag: &str) -> Result<()>;
    /// Detaches every tag starting with `prefix`.
    fn untag(&mut self, prefix: &str) -> Result<()>;
    fn tags(&mut self) -> Result<Vec<String>>;
    /// The photo's sidecar, after darktable has written it.
    fn sidecar_text(&mut self) -> Result<String>;
    /// Renders the photo with its sidecar (darktable-cli), longest edge `size`.
    fn render(&mut self, size: u32) -> Result<crate::aurora::Image>;

    // US-10: darktable's duplicates of the photo under test
    /// The photo and its duplicates: sidecar, duplicate index (0: the original), tags.
    fn versions(&mut self) -> Result<Vec<(PathBuf, u32, Vec<String>)>>;
    /// The owner starts the tool on the photo and its duplicates.
    fn start_tool_on_versions(&mut self) -> Result<()>;
    /// A change by hand in the lighttable to the duplicate with this index.
    fn change_version(&mut self, index: u32) -> Result<()>;
    /// Renders the photo with this sidecar (one of its versions).
    fn render_version(&mut self, sidecar: &Path, size: u32) -> Result<crate::aurora::Image>;
}

/// Which driver the next scenarios use.
static DRIVER: Mutex<Option<Arc<Mutex<dyn Driver>>>> = Mutex::new(None);

/// What the `@darktable-cli` scenarios render with: darktable-cli and the owner's photos.
pub struct CliContext {
    pub check: AuroraCheck,
    pub photo_root: PathBuf,
    /// US-23: made on first use (it may download the sky model).
    pub horizon: std::sync::OnceLock<crate::horizon::Finder>,
    #[allow(clippy::type_complexity)]
    pub make_horizon: Box<dyn Fn() -> anyhow::Result<crate::horizon::Finder> + Send + Sync>,
}

static CLI: Mutex<Option<Arc<CliContext>>> = Mutex::new(None);

/// A plan as `process::plan` makes it.
type Plan = Vec<(PathBuf, Vec<crate::process::Step>)>;

#[derive(World)]
#[world(init = Self::new)]
pub struct ScenarioWorld {
    exposure: Option<Exposure>,
    /// A real photo under test (`@darktable-cli`).
    photo: Option<PathBuf>,
    class: Option<Class>,
    /// Photos of the scenario's folder, and those processed before the scenario's action.
    folder: Vec<PathBuf>,
    processed_before: Vec<PathBuf>,
    /// US-9: the scenario works on the driver's photo under test.
    on_driver: bool,
    import_sidecar: Option<String>,
    edit_before: Option<String>,
    upgrade: (Option<String>, Option<String>),
    blocked: Option<&'static str>,
    /// US-10: the sky target, a built edit, capture times, a planned night.
    sky_target: Option<f64>,
    aurora_xmp: Option<String>,
    times: Vec<f64>,
    night: Option<(crate::process::Handover, Plan)>,
    night_reached: bool,
    /// US-21: the night planned is of night photos with a bright sky; a sky's verdict.
    night_bright: bool,
    sky_bright: Option<bool>,
    /// US-23: the skyline the tool found.
    skyline: Option<crate::horizon::Skyline>,
    /// US-12: photos for the proposal rule (gaps, focal lengths), and the proposals' sizes.
    shots: Vec<crate::panorama::Shot>,
    proposal_sizes: Option<Vec<usize>>,
    /// US-8: the folder's edits (fingerprint, sorted tags) before the second run.
    edits_before: Vec<(String, Vec<String>)>,
    /// US-14: the owner's answer tags, and what the to-do panel showed.
    answer_tags: Vec<String>,
    todo_summary: Option<String>,
    /// US-26: whether the made-up check render shows aurora, and whether it was rendered.
    check_shows_aurora: Option<bool>,
    checked: bool,
    /// US-15: the scenario's film rolls (first, second, third).
    rolls: Vec<Vec<PathBuf>>,
    /// US-25: the library's rows (folder, photo, tag) and the printed status.
    library_rows: Vec<crate::status::Row>,
    cutoff: Option<(i32, u32, u32)>,
    status: Option<String>,
    /// US-17: a darktable configuration directory photoflow setup is run on.
    setup_dir: Option<PathBuf>,
    /// US-13: the panorama's file before the scenario's action.
    picture: Option<Vec<u8>>,
    /// US-16: an edit, the preset chosen for it, and the warnings shown before the action.
    export_edit: Option<crate::sidecar::History>,
    export_preset: Option<&'static str>,
    warnings_before: u32,
    driver: Arc<Mutex<dyn Driver>>,
}

impl std::fmt::Debug for ScenarioWorld {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScenarioWorld")
            .field("exposure", &self.exposure)
            .field("photo", &self.photo)
            .field("class", &self.class)
            .finish()
    }
}

impl ScenarioWorld {
    fn new() -> Self {
        let driver = DRIVER.lock().unwrap().clone();
        Self {
            exposure: None,
            photo: None,
            class: None,
            folder: Vec::new(),
            processed_before: Vec::new(),
            on_driver: false,
            import_sidecar: None,
            edit_before: None,
            upgrade: (None, None),
            blocked: None,
            edits_before: Vec::new(),
            answer_tags: Vec::new(),
            todo_summary: None,
            check_shows_aurora: None,
            checked: false,
            rolls: Vec::new(),
            library_rows: Vec::new(),
            cutoff: None,
            status: None,
            setup_dir: None,
            picture: None,
            export_edit: None,
            export_preset: None,
            warnings_before: 0,
            shots: Vec::new(),
            proposal_sizes: None,
            skyline: None,
            sky_target: None,
            aurora_xmp: None,
            times: Vec::new(),
            night: None,
            night_reached: true,
            night_bright: false,
            sky_bright: None,
            // without a configured driver every scenario gets a fresh simulated darktable
            driver: driver.unwrap_or_else(|| Arc::new(Mutex::new(sim::Sim::default()))),
        }
    }

    fn with<T>(&self, what: &str, f: impl FnOnce(&mut dyn Driver) -> Result<T>) -> T {
        // a failed step must not fail the following scenarios
        let mut d = self.driver.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut *d).unwrap_or_else(|e| panic!("{what}: {e:#}"))
    }
}

/// Which scenarios to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selection {
    /// Everything that is built (not `@wip`), against the simulated darktable.
    Simulated,
    /// The `@darktable` scenarios that can run unattended, against the given driver.
    Darktable,
    /// The `@darktable-cli` scenarios, with the context set by [`run_cli`].
    DarktableCli,
}

fn tagged(tags: &[String], t: &str) -> bool {
    tags.iter().any(|x| x == t)
}

/// Writes the built-in feature files to `dir`.
pub fn write_features(dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    for (name, text) in FEATURES {
        std::fs::write(dir.join(name), text)?;
    }
    Ok(dir.to_path_buf())
}

/// Runs the scenarios in `features`; with `driver` they run against it, otherwise each scenario
/// gets a fresh simulated darktable. Returns whether all passed.
/// Whether a scenario belongs to `selection` and, with `only`, mentions it (case-insensitive) in
/// its feature file's name, feature, rule or scenario name.
fn wanted(
    selection: Selection,
    only: Option<&str>,
    file: &str,
    feature: &gherkin::Feature,
    rule: Option<&gherkin::Rule>,
    scenario: &gherkin::Scenario,
) -> bool {
    let all: Vec<&[String]> = [
        Some(&feature.tags[..]),
        rule.map(|r| &r.tags[..]),
        Some(&scenario.tags[..]),
    ]
    .into_iter()
    .flatten()
    .collect();
    let has = |t: &str| all.iter().any(|tags| tagged(tags, t));
    let in_selection = match selection {
        Selection::Simulated => !has("wip") && !has("darktable-cli") && !has("darktable-app"),
        Selection::Darktable => {
            (has("darktable") || has("darktable-app")) && !has("wip") && !has("manual")
        }
        Selection::DarktableCli => has("darktable-cli") && !has("wip") && !has("manual"),
    };
    let matches = only.is_none_or(|o| {
        let o = o.to_lowercase();
        [
            file,
            &feature.name,
            rule.map_or("", |r| &r.name),
            &scenario.name,
        ]
        .iter()
        .any(|t| t.to_lowercase().contains(&o))
    });
    in_selection && matches
}

/// How many built-in scenarios `selection` and `only` pick.
pub fn count(selection: Selection, only: Option<&str>) -> usize {
    let mut n = 0;
    for (name, text) in FEATURES {
        let Ok(f) = gherkin::Feature::parse(text, gherkin::GherkinEnv::default()) else {
            continue;
        };
        n += f
            .scenarios
            .iter()
            .filter(|s| wanted(selection, only, name, &f, None, s))
            .count();
        for r in &f.rules {
            n += r
                .scenarios
                .iter()
                .filter(|s| wanted(selection, only, name, &f, Some(r), s))
                .count();
        }
    }
    n
}

/// Runs the scenarios in `features` that `selection` and `only` pick; with `driver` they run
/// against it, otherwise each scenario gets a fresh simulated darktable. Returns whether all passed.
pub fn run(
    features: &Path,
    selection: Selection,
    only: Option<&str>,
    driver: Option<Arc<Mutex<dyn Driver>>>,
) -> bool {
    *DRIVER.lock().unwrap() = driver;
    let only = only.map(str::to_string);
    let writer = futures::executor::block_on(
        ScenarioWorld::cucumber()
            // not the program's own command line (photoflow's arguments aren't cucumber's)
            .with_cli(cucumber::cli::Opts::<_, _, _, cucumber::cli::Empty>::default())
            .max_concurrent_scenarios(1)
            .fail_on_skipped()
            .filter_run(features, move |feature, rule, scenario| {
                let file = feature
                    .path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                wanted(selection, only.as_deref(), &file, feature, rule, scenario)
            }),
    );
    *DRIVER.lock().unwrap() = None;
    !writer.execution_has_failed() && writer.parsing_errors() == 0
}

/// Runs the `@darktable-cli` scenarios in `features` with `ctx`. Returns whether all passed.
pub fn run_cli(features: &Path, only: Option<&str>, ctx: CliContext) -> bool {
    *CLI.lock().unwrap() = Some(Arc::new(ctx));
    let ok = run(features, Selection::DarktableCli, only, None);
    *CLI.lock().unwrap() = None;
    ok
}

/// Scenarios (and example rows) tagged `@manual` in the built-in features, as "feature: scenario".
pub fn manual_checks() -> Vec<String> {
    let mut out = Vec::new();
    for (name, text) in FEATURES {
        let Ok(f) = gherkin::Feature::parse(text, gherkin::GherkinEnv::default()) else {
            out.push(format!("{name}: cannot be read"));
            continue;
        };
        let scenarios = f
            .scenarios
            .iter()
            .chain(f.rules.iter().flat_map(|r| r.scenarios.iter()));
        // a rule that is checked by hand as a whole
        for r in f
            .rules
            .iter()
            .filter(|r| tagged(&r.tags, "manual") && !tagged(&r.tags, "wip"))
        {
            out.push(format!("{}: {}", f.name, r.name));
        }
        for sc in scenarios {
            if tagged(&sc.tags, "wip") {
                continue;
            }
            if tagged(&sc.tags, "manual") {
                out.push(format!("{}: {}", f.name, sc.name));
            }
            for ex in sc.examples.iter().filter(|e| tagged(&e.tags, "manual")) {
                let rows = ex.table.as_ref().map(|t| {
                    t.rows
                        .iter()
                        .skip(1)
                        .map(|r| r.join(", "))
                        .collect::<Vec<_>>()
                        .join("; ")
                });
                out.push(format!(
                    "{}: {} — {}",
                    f.name,
                    sc.name,
                    rows.unwrap_or_default()
                ));
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// US-7 — Classify day, night and aurora
// ---------------------------------------------------------------------------------------------

/// "1/250" or "4" (seconds).
fn shutter(s: &str) -> f64 {
    match s.split_once('/') {
        Some((a, b)) => a.parse::<f64>().unwrap() / b.parse::<f64>().unwrap(),
        None => s.parse().unwrap(),
    }
}

/// "f/8", or "manual" for a lens that doesn't report its aperture.
fn aperture(s: &str) -> Option<f64> {
    if s == "manual" {
        return None;
    }
    Some(
        s.strip_prefix("f/")
            .expect("aperture like f/8 or manual")
            .parse()
            .unwrap(),
    )
}

#[given(expr = "a photo taken at {word} s, aperture {word} and ISO {int}")]
fn photo_taken(w: &mut ScenarioWorld, t: String, f: String, iso: u32) {
    w.exposure = Some(Exposure {
        time: shutter(&t),
        aperture: aperture(&f),
        iso: f64::from(iso),
    });
}

#[then(expr = "its scene brightness is {float}")]
fn brightness_is(w: &mut ScenarioWorld, ev: f64) {
    let got = scene::ev100(w.exposure.as_ref().unwrap());
    assert!(
        (got - ev).abs() < 0.05,
        "scene brightness {got:.2}, expected {ev}"
    );
}

#[then(expr = "it is a {word} photo")]
fn class_is(w: &mut ScenarioWorld, class: String) {
    let expected = match class.as_str() {
        "day" => Scene::Day,
        "night" => Scene::Night,
        "unclear" => Scene::Unclear,
        other => panic!("unknown class {other}"),
    };
    assert_eq!(scene::classify(w.exposure.as_ref().unwrap()), expected);
}

#[given(expr = "a photo with scene brightness {float}")]
fn photo_with_brightness(w: &mut ScenarioWorld, ev: f64) {
    // 1 s at ISO 100: EV100 = log2(f²)
    w.exposure = Some(Exposure {
        time: 1.0,
        aperture: Some(2f64.powf(ev / 2.0)),
        iso: 100.0,
    });
}

/// A night photo of the reference set (data/reference-set.toml), found below the photo root.
fn reference_night_photo(w: &mut ScenarioWorld, file: &str, year: u16) {
    let ctx = CLI
        .lock()
        .unwrap()
        .clone()
        .expect("needs darktable-cli (self-test only)");
    let raw = locate(&ctx.photo_root, year, file).unwrap_or_else(|e| panic!("{e:#}"));
    w.exposure = Some(crate::exif::read(&raw).unwrap_or_else(|e| panic!("{e:#}")));
    w.photo = Some(raw);
}

#[given("a night photo with a green band in the sky")]
fn night_with_aurora(w: &mut ScenarioWorld) {
    reference_night_photo(w, "_DSC3735.ARW", 2019); // bright green aurora
}

#[given("a night photo with a dark, colourless sky")]
fn night_without_aurora(w: &mut ScenarioWorld) {
    reference_night_photo(w, "_DSC0906.ARW", 2018); // stars and a summit cross
}

#[when("the photos are processed")]
fn processed(w: &mut ScenarioWorld) {
    if let (Some(accepted), Some(installed)) = w.upgrade.clone() {
        w.blocked = crate::process::upgrade_block(Some(&accepted), &installed);
        return;
    }
    if !w.shots.is_empty() {
        let p = crate::panorama::proposals(&w.shots);
        w.proposal_sizes = Some(p.iter().map(Vec::len).collect());
        return;
    }
    if w.on_driver {
        w.edit_before = Some(w.with("read the sidecar", |d| d.sidecar_text()));
        start_tool(w);
        return;
    }
    if !w.folder.is_empty() {
        let folder = w.folder.clone();
        w.with("start the tool", |d| d.start_tool_on(&folder));
        return;
    }
    let exposure = w.exposure.expect("a photo");
    let photo = w.photo.clone();
    let answer = classify::answer(&w.answer_tags);
    let (made_up, checked) = (w.check_shows_aurora, &mut w.checked);
    let class = classify::classify(&exposure, answer, || {
        *checked = true;
        if let Some(aurora) = made_up {
            return Ok(check_render(aurora));
        }
        let ctx = CLI.lock().unwrap().clone();
        match (ctx, photo) {
            (Some(ctx), Some(raw)) => ctx.check.render(&raw),
            _ => anyhow::bail!("a night photo needs a real photo and darktable-cli"),
        }
    });
    w.class = Some(class.unwrap_or_else(|e| panic!("processing: {e:#}")));
}

#[then("it is an aurora photo")]
fn is_aurora(w: &mut ScenarioWorld) {
    assert_eq!(w.class, Some(Class::Aurora));
}

#[then("it is a night photo without aurora")]
fn is_night_without_aurora(w: &mut ScenarioWorld) {
    assert_eq!(w.class, Some(Class::Night));
}

#[then(expr = "the open step {string} lists the photo")]
fn open_step_lists(w: &mut ScenarioWorld, name: String) {
    if w.on_driver {
        let tags = w.with("read the tags", |d| d.tags());
        let tag = format!("{}{name}", crate::process::OPEN_TAG);
        assert!(tags.contains(&tag), "no open step {name:?}: {tags:?}");
        return;
    }
    match w.class {
        Some(Class::Ask(q)) => assert_eq!(q.open_step(), name),
        other => panic!("no open step for the photo: {other:?}"),
    }
}

// ---------------------------------------------------------------------------------------------
// US-26 — Override the classification
// ---------------------------------------------------------------------------------------------

/// A made-up check render: a grey sky, with aurora in it columns of green blocks.
fn check_render(aurora: bool) -> crate::aurora::Image {
    let (width, height) = (300, 200);
    let mut rgb = Vec::with_capacity(width * height * 3);
    for _ in 0..height {
        for x in 0..width {
            let green = aurora && (x / 10) % 2 == 0;
            rgb.extend(if green {
                [0.05, 0.2, 0.05]
            } else {
                [0.1, 0.1, 0.1]
            });
        }
    }
    let img = crate::aurora::Image { width, height, rgb };
    assert_eq!(
        crate::aurora::has_aurora(&img),
        aurora,
        "the made-up check render"
    );
    img
}

#[given(
    regex = r"^a photo with scene brightness (-?[\d.]+) whose check render shows (no )?aurora$"
)]
fn photo_with_check(w: &mut ScenarioWorld, ev: String, no: String) {
    photo_with_brightness(w, ev.parse().unwrap());
    w.check_shows_aurora = Some(no.is_empty());
}

#[given(expr = "it is tagged {string}")]
fn it_is_tagged(w: &mut ScenarioWorld, tags: String) {
    w.answer_tags = tags.split('+').map(str::to_string).collect();
}

#[then(expr = "its class is {word}")]
fn its_class_is(w: &mut ScenarioWorld, class: String) {
    let want = match class.as_str() {
        "day" => Class::Day,
        "night" => Class::Night,
        "aurora" => Class::Aurora,
        other => panic!("unknown class {other}"),
    };
    assert_eq!(w.class, Some(want));
}

#[then("no aurora check has been made")]
fn no_check(w: &mut ScenarioWorld) {
    assert!(!w.checked, "the check render was made");
}

#[when(expr = "I tag it {string} and {string} and start the tool on it")]
fn tag_two_and_start(w: &mut ScenarioWorld, a: String, b: String) {
    w.with("tag", |d| d.tag(&a));
    w.with("tag", |d| d.tag(&b));
    start_tool(w);
}

#[then(expr = "of the class buttons only {string} can be pressed")]
fn only_class_buttons(w: &mut ScenarioWorld, want: String) {
    let active: Vec<String> = buttons(w)
        .1
        .split(", ")
        .filter(|b| ["day", "night", "aurora"].contains(b))
        .map(str::to_string)
        .collect();
    let mut want: Vec<String> = want
        .split(", ")
        .filter(|b| !b.is_empty())
        .map(str::to_string)
        .collect();
    want.sort();
    let mut active = active;
    active.sort();
    assert_eq!(active, want);
}

#[then(expr = "the buttons {string} are in one row after {string}")]
fn buttons_in_row(w: &mut ScenarioWorld, labels: String, caption: String) {
    let rows = w.with("read the rows", |d| d.todo("rows", ""));
    let want = format!("{caption}\t{labels}");
    assert!(
        rows.lines().any(|r| r == want),
        "no row {want:?} in:\n{rows}"
    );
}

#[when(expr = "I point at the button {string} in the to-do panel")]
fn point_at(w: &mut ScenarioWorld, button: String) {
    w.todo_summary = Some(w.with("read the tooltip", |d| d.todo("tooltip", &button)));
}

#[then(expr = "its tooltip says {string}")]
fn tooltip_says(w: &mut ScenarioWorld, want: String) {
    assert_eq!(w.todo_summary.as_deref(), Some(want.as_str()));
}

#[then(expr = "the first photo carries the tag {string}")]
fn first_carries_tag(w: &mut ScenarioWorld, tag: String) {
    let first = w.folder[0].clone();
    let tags = w.with("read tags", |d| d.tags_of(&first));
    assert!(tags.contains(&tag), "no {tag} on the first photo: {tags:?}");
}

#[then(expr = "the first photo doesn't carry the tag {string}")]
fn first_doesnt_carry(w: &mut ScenarioWorld, tag: String) {
    let first = w.folder[0].clone();
    let tags = w.with("read tags", |d| d.tags_of(&first));
    assert!(
        !tags.contains(&tag),
        "{tag} still on the first photo: {tags:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// US-9 — Day auto-edit (against the darktable application: real imports, renders)
// ---------------------------------------------------------------------------------------------

fn start_tool(w: &mut ScenarioWorld) {
    let photo = w.with("the photo under test", |d| d.current_photo());
    w.with("start the tool", |d| d.start_tool_on(&[photo]));
}

fn day_photo(w: &mut ScenarioWorld, from: Option<(&str, u16)>) {
    w.on_driver = true;
    match from {
        None => w.with("import a photo", |d| d.unedited()),
        Some((file, year)) => w.with("import a photo", |d| d.unedited_from(file, year)),
    }
    w.import_sidecar = Some(w.with("read the sidecar", |d| d.sidecar_text()));
}

/// The reference set's bright snow scene with clipped highlights.
const SNOW: (&str, u16) = ("_DSC6299.ARW", 2023);

#[given("an unedited day photo")]
fn unedited_day(w: &mut ScenarioWorld) {
    day_photo(w, None);
}

#[given("a day photo the tool has edited")]
fn day_edited(w: &mut ScenarioWorld) {
    day_photo(w, None);
    start_tool(w);
}

#[given(expr = "a day photo the tool has edited {}")]
fn day_edited_with(w: &mut ScenarioWorld, how: String) {
    day_photo(w, None);
    let tag = match how.as_str() {
        "in sigmoid" => "photoflow|look|sigmoid",
        "with dehaze" => "photoflow|dehaze|on",
        other => panic!("unknown: {other}"),
    };
    w.with("tag", |d| d.tag(tag));
    start_tool(w);
}

#[given("a day photo whose brightest parts are clipped")]
fn day_clipped(w: &mut ScenarioWorld) {
    // backlit, blown sky next to the sun (1.5 % of the frame clipped)
    day_photo(w, Some(("_DSC0831.ARW", 2018)));
}

#[given("an unedited day photo of a bright snow scene")]
fn day_snow(w: &mut ScenarioWorld) {
    day_photo(w, Some(SNOW));
}

#[given("a day photo of a bright snow scene the tool has edited")]
fn day_snow_edited(w: &mut ScenarioWorld) {
    day_photo(w, Some(SNOW));
    start_tool(w);
}

#[given(expr = "a day photo tagged {string} and {string}")]
fn day_tagged_two(w: &mut ScenarioWorld, a: String, b: String) {
    day_photo(w, None);
    w.with("tag", |d| d.tag(&a));
    w.with("tag", |d| d.tag(&b));
}

#[when(expr = "I tag it {string} and start the tool on it")]
fn tag_and_start(w: &mut ScenarioWorld, tag: String) {
    w.with("tag", |d| d.tag(&tag));
    start_tool(w);
}

#[when(expr = "I replace its tag with {string} and start the tool on it")]
fn retag_and_start(w: &mut ScenarioWorld, tag: String) {
    let group = &tag[..tag.rfind('|').expect("a tag like a|b|c") + 1];
    w.with("untag", |d| d.untag(group));
    w.with("tag", |d| d.tag(&tag));
    start_tool(w);
}

fn edit(w: &mut ScenarioWorld) -> crate::sidecar::History {
    let text = w.with("read the sidecar", |d| d.sidecar_text());
    crate::sidecar::parse(&text).unwrap_or_else(|e| panic!("the sidecar: {e:#}"))
}

fn has_step(h: &crate::sidecar::History, op: &str, name: &str) -> bool {
    h.steps
        .iter()
        .any(|s| s.operation == op && s.multi_name == name)
}

#[then(expr = "its edit has the look {string} and local contrast {string}")]
fn edit_has_look(w: &mut ScenarioWorld, look: String, lc: String) {
    let h = edit(w);
    let (want, not) = match look.as_str() {
        "AgX punchy" => (
            vec![("agx", "photoflow AgX punchy")],
            ("sigmoid", "photoflow sigmoid ACES"),
        ),
        "sigmoid ACES with vibrant colors" => (
            vec![
                ("sigmoid", "photoflow sigmoid ACES"),
                ("colorbalancergb", "photoflow vibrant colors"),
            ],
            ("agx", "photoflow AgX punchy"),
        ),
        other => panic!("unknown look {other}"),
    };
    for (op, name) in want {
        assert!(has_step(&h, op, name), "no {name}");
    }
    assert!(!has_step(&h, not.0, not.1), "still {}", not.1);
    assert_eq!(lc, "clarity");
    assert!(has_step(&h, "bilat", "photoflow clarity"), "no clarity");
}

#[then(expr = "its brightest {int} % sit at {float} in the edit's rendering")]
fn brightest_at(w: &mut ScenarioWorld, pct: u32, target: f64) {
    let img = w.with("render the edit", |d| {
        d.render(crate::day_edit::RENDER_SIZE)
    });
    let got = crate::day_edit::stats(&img, 1.0 - f64::from(pct) / 100.0).percentile;
    assert!(
        (got.log2() - target.log2()).abs() <= 0.1,
        "brightest {pct} % at {got:.3}, expected {target}"
    );
}

#[then("its edit contains no sharpening")]
fn no_sharpening(w: &mut ScenarioWorld) {
    let h = edit(w);
    assert!(
        !h.steps.iter().any(|s| s.operation == "sharpen"),
        "sharpening in the edit"
    );
}

#[then("every step darktable applied on import is still in its edit")]
fn import_kept(w: &mut ScenarioWorld) {
    let import =
        crate::sidecar::parse(w.import_sidecar.as_ref().expect("an imported photo")).unwrap();
    let h = edit(w);
    // the display transform, the exposure and sharpening are what the tool replaces
    let replaced = [
        "filmicrgb",
        "sigmoid",
        "agx",
        "basecurve",
        "filmic",
        "sharpen",
        "exposure",
    ];
    for s in import
        .steps
        .iter()
        .filter(|s| !replaced.contains(&s.operation.as_str()))
    {
        assert!(
            h.steps.contains(s),
            "{} ({}) from the import is gone",
            s.operation,
            s.multi_name
        );
    }
}

#[then(expr = "its edit also has diffuse or sharpen {string}")]
fn has_dehaze(w: &mut ScenarioWorld, preset: String) {
    assert_eq!(preset, "dehaze");
    assert!(
        has_step(&edit(w), "diffuse", "photoflow dehaze"),
        "no dehaze"
    );
}

#[then(expr = "its edit has no diffuse or sharpen {string}")]
fn no_dehaze(w: &mut ScenarioWorld, preset: String) {
    assert_eq!(preset, "dehaze");
    assert!(
        !has_step(&edit(w), "diffuse", "photoflow dehaze"),
        "dehaze still in the edit"
    );
}

#[then(expr = "the open step {string} doesn't list the photo")]
fn open_step_absent(w: &mut ScenarioWorld, name: String) {
    let tags = w.with("read the tags", |d| d.tags());
    let tag = format!("{}{name}", crate::process::OPEN_TAG);
    assert!(!tags.contains(&tag), "open step {name:?} is there");
}

#[then("the tool leaves its edit as it was")]
fn edit_unchanged(w: &mut ScenarioWorld) {
    let before = crate::sidecar::parse(w.edit_before.as_ref().expect("processed")).unwrap();
    assert_eq!(
        edit(w).fingerprint(),
        before.fingerprint(),
        "the edit changed"
    );
}

#[given(expr = "the self-test was last accepted with darktable {word}")]
fn accepted_with(w: &mut ScenarioWorld, version: String) {
    w.upgrade.0 = Some(format!("darktable {version}"));
}

#[given(expr = "darktable {word} is installed")]
fn installed(w: &mut ScenarioWorld, version: String) {
    w.upgrade.1 = Some(format!("darktable {version}"));
}

#[then(expr = "the tool edits no photo and reports {string}")]
fn edits_blocked(w: &mut ScenarioWorld, report: String) {
    assert_eq!(w.blocked, Some(report.as_str()));
}

// ---------------------------------------------------------------------------------------------
// US-10 — Aurora auto-edit
// ---------------------------------------------------------------------------------------------

/// The reference set's aurora photo over snow (scene ratio 0.78; on very dark land, as on
/// _DSC3735, the land's colour correction has nothing to work on).
const AURORA: (&str, u16) = ("_DSC7371.ARW", 2024);

#[given("an unedited aurora photo")]
fn unedited_aurora(w: &mut ScenarioWorld) {
    day_photo(w, Some(AURORA));
}

#[given("an aurora photo the tool has edited in an undecided night")]
fn aurora_undecided(w: &mut ScenarioWorld) {
    day_photo(w, Some(AURORA));
    start_tool(w);
}

#[given(expr = "an aurora photo the tool has edited in a {string} night")]
fn aurora_in_night(w: &mut ScenarioWorld, colour: String) {
    day_photo(w, Some(AURORA));
    let tag = format!("{}{colour}", crate::nights::NIGHT_COLOUR_TAG);
    w.with("tag", |d| d.tag(&tag));
    start_tool(w);
}

#[then("its edit has the aurora look")]
fn aurora_look(w: &mut ScenarioWorld) {
    let h = edit(w);
    for (op, name) in [
        ("denoiseprofile", "photoflow chroma only"),
        ("denoiseprofile", "photoflow luma 0.7"),
        ("bilat", "photoflow clarity"),
        ("bilat", "photoflow clarity 2"),
        ("sigmoid", "photoflow sigmoid ACES"),
        ("colorbalancergb", "photoflow vibrant colors"),
    ] {
        assert!(has_step(&h, op, name), "no {name}");
    }
}

fn colour_named(name: &str) -> crate::aurora_edit::SkyColour {
    match name {
        "neutral blue" => crate::aurora_edit::SkyColour::NeutralBlue,
        "blue-violet" => crate::aurora_edit::SkyColour::BlueViolet,
        other => panic!("unknown sky colour {other}"),
    }
}

fn assert_sky_colour(img: &crate::aurora::Image, name: &str) {
    let (_, rg, bg) = crate::aurora_edit::sky_stats(img).unwrap();
    let (tr, tb) = colour_named(name).target();
    assert!(
        (rg / tr).ln().abs() < 0.08 && (bg / tb).ln().abs() < 0.08,
        "sky background R/G {rg:.3}, B/G {bg:.3}; {name} is {tr}, {tb}"
    );
}

#[then(expr = "its sky sits at {float} in the edit's rendering")]
fn sky_at(w: &mut ScenarioWorld, target: f64) {
    let img = w.with("render the edit", |d| {
        d.render(crate::aurora_edit::RENDER_SIZE)
    });
    let (l50, _, _) = crate::aurora_edit::sky_stats(&img).unwrap();
    assert!(
        (l50.log2() - target.log2()).abs() <= 0.12,
        "sky at {l50:.3}, expected {target}"
    );
}

#[then(expr = "its sky background is {string}")]
fn sky_background(w: &mut ScenarioWorld, name: String) {
    let img = w.with("render the edit", |d| {
        d.render(crate::aurora_edit::RENDER_SIZE)
    });
    assert_sky_colour(&img, &name);
}

#[then("its edit has a colour correction masked to the land")]
fn land_step(w: &mut ScenarioWorld) {
    assert!(
        has_step(&edit(w), "channelmixerrgb", "photoflow foreground"),
        "no colour correction of the land"
    );
    let text = w.with("read the sidecar", |d| d.sidecar_text());
    assert!(
        text.contains(r#"darktable:mask_type="2""#) && text.contains("photoflow land"),
        "no path along the skyline"
    );
}

#[then(expr = "the land is {string} in the edit's rendering")]
fn land_colour(w: &mut ScenarioWorld, name: String) {
    assert_eq!(name, "slightly blue snow");
    let img = w.with("render the edit", |d| {
        d.render(crate::aurora_edit::RENDER_SIZE)
    });
    // the bottom fifth of the frame, well below this photo's horizon
    let low = crate::horizon::Skyline {
        columns: vec![Some(0.75); 96],
    };
    let (_, rg, bg) = crate::aurora_edit::land_stats(&img, &low).expect("land");
    let (tr, tb) = crate::aurora_edit::LAND_TARGET;
    assert!(
        (rg / tr).ln().abs() < 0.1 && (bg / tb).ln().abs() < 0.1,
        "land R/G {rg:.3}, B/G {bg:.3}; slightly blue snow is {tr}, {tb}"
    );
}

#[then(expr = "it has a comparison duplicate whose sky background is {string}")]
fn comparison_duplicate(w: &mut ScenarioWorld, name: String) {
    let versions = w.with("list the duplicates", |d| d.versions());
    let dup = versions
        .iter()
        .find(|v| {
            v.1 > 0
                && v.2
                    .iter()
                    .any(|t| t.starts_with(crate::nights::COMPARISON_TAG))
        })
        .unwrap_or_else(|| panic!("no comparison duplicate: {versions:?}"))
        .0
        .clone();
    let img = w.with("render the duplicate", |d| {
        d.render_version(&dup, crate::aurora_edit::RENDER_SIZE)
    });
    assert_sky_colour(&img, &name);
}

fn comparisons(w: &mut ScenarioWorld) -> usize {
    w.with("list the duplicates", |d| d.versions())
        .iter()
        .filter(|v| {
            v.1 > 0
                && v.2
                    .iter()
                    .any(|t| t.starts_with(crate::nights::COMPARISON_TAG))
        })
        .count()
}

#[when(expr = "I tag it {string} and start the tool on the night's photos")]
fn tag_and_start_night(w: &mut ScenarioWorld, tag: String) {
    w.with("tag", |d| d.tag(&tag));
    w.with("start the tool", |d| d.start_tool_on_versions());
}

#[given("I changed its comparison duplicate by hand")]
fn change_duplicate(w: &mut ScenarioWorld) {
    w.with("change the duplicate", |d| d.change_version(1));
}

#[then("its comparison duplicate is removed")]
fn duplicate_removed(w: &mut ScenarioWorld) {
    assert_eq!(comparisons(w), 0, "the comparison duplicate is still there");
}

#[then("its comparison duplicate is still there")]
fn duplicate_kept(w: &mut ScenarioWorld) {
    assert_eq!(comparisons(w), 1, "the comparison duplicate is gone");
}

#[when("the tool compares its foreground with its sky")]
fn compares_foreground(w: &mut ScenarioWorld) {
    let ctx = CLI
        .lock()
        .unwrap()
        .clone()
        .expect("needs darktable-cli (self-test only)");
    let raw = w.photo.clone().expect("a photo");
    let check = ctx.check.render(&raw).unwrap_or_else(|e| panic!("{e:#}"));
    w.sky_target = Some(crate::aurora_edit::sky_target(
        crate::aurora_edit::scene_ratio(&check),
    ));
}

#[then(expr = "its sky target is {float}")]
fn sky_target_is(w: &mut ScenarioWorld, target: f64) {
    assert_eq!(w.sky_target, Some(target));
}

#[given("an aurora photo without land")]
fn aurora_without_land(w: &mut ScenarioWorld) {
    w.skyline = Some(crate::horizon::Skyline {
        columns: vec![Some(1.0); 96],
    });
}

#[when("its aurora edit is built")]
fn aurora_edit_built(w: &mut ScenarioWorld) {
    // a render that already shows the sky at its target: solving ends at once
    let (tr, tb) = crate::aurora_edit::SkyColour::NeutralBlue.target();
    let g = (0.24 / (0.2126 * tr + 0.7152 + 0.0722 * tb)) as f32;
    let px = [g * tr as f32, g, g * tb as f32];
    let mut render = |_: &str| -> anyhow::Result<crate::aurora::Image> {
        Ok(crate::aurora::Image {
            width: 30,
            height: 20,
            rgb: px.iter().copied().cycle().take(30 * 20 * 3).collect(),
        })
    };
    let line = w.skyline.clone().expect("a skyline");
    let solved = crate::aurora_edit::solve(
        AURORA_IMPORT,
        crate::aurora_edit::SkyColour::NeutralBlue,
        0.24,
        Some(&line),
        &mut render,
    )
    .unwrap_or_else(|e| panic!("{e:#}"));
    w.aurora_xmp = Some(solved.xmp);
}

#[then("its edit has no colour correction for the land")]
fn no_land_step(w: &mut ScenarioWorld) {
    let h = crate::sidecar::parse(w.aurora_xmp.as_ref().expect("built")).unwrap();
    assert!(
        !h.steps.iter().any(|s| s.operation == "channelmixerrgb"),
        "a land step without land"
    );
}

/// "22:40, 01:15 the next day" → capture times in seconds (a fixed first day).
fn times_of(text: &str) -> Vec<f64> {
    let day0 = 86400.0 * 20000.0;
    text.split(',')
        .map(|t| {
            let t = t.trim();
            let (clock, next) = match t.strip_suffix(" the next day") {
                Some(c) => (c, 1.0),
                None => (t, 0.0),
            };
            let (h, m) = clock.split_once(':').expect("hh:mm");
            day0 + next * 86400.0
                + h.parse::<f64>().unwrap() * 3600.0
                + m.parse::<f64>().unwrap() * 60.0
        })
        .collect()
}

#[given(expr = "aurora photos taken at {}")]
fn photos_taken_at(w: &mut ScenarioWorld, times: String) {
    w.times = times_of(&times);
}

#[then(expr = "they belong to {}")]
fn belong_to(w: &mut ScenarioWorld, nights: String) {
    let mut n: Vec<i64> = w.times.iter().map(|&t| crate::nights::night(t)).collect();
    n.dedup();
    let want = match nights.as_str() {
        "one night" => 1,
        "two nights" => 2,
        other => panic!("unknown: {other}"),
    };
    assert_eq!(n.len(), want, "nights {n:?}");
}

/// A simulated night: aurora photos a minute apart, edited without rendering.
struct NightTools {
    reached: bool,
    /// Night photos without aurora (with a bright sky) instead of aurora photos.
    night: bool,
}

const AURORA_IMPORT: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description xmlns:darktable="http://darktable.sf.net/" darktable:history_end="1" darktable:iop_order_version="4">
<darktable:history><rdf:Seq>
<rdf:li darktable:num="0" darktable:operation="temperature" darktable:enabled="1" darktable:modversion="4" darktable:params="0000004000000040000000400000000004000000" darktable:multi_name="" darktable:multi_priority="0"/>
</rdf:Seq></darktable:history></rdf:Description></rdf:RDF></x:xmpmeta>"#;

impl crate::process::Tools for NightTools {
    fn classify(&mut self, _: &crate::process::Photo) -> anyhow::Result<Class> {
        Ok(if self.night {
            Class::Night
        } else {
            Class::Aurora
        })
    }
    fn sidecar_text(&mut self, _: &crate::process::Photo) -> anyhow::Result<String> {
        Ok(AURORA_IMPORT.to_string())
    }
    fn day_edit(
        &mut self,
        _: &crate::process::Photo,
        _: &str,
        _: crate::day_edit::Wanted,
    ) -> anyhow::Result<crate::day_edit::Solved> {
        unreachable!()
    }
    fn clipped_share(&mut self, _: &crate::process::Photo) -> anyhow::Result<f64> {
        unreachable!()
    }
    fn night_edit(
        &mut self,
        _: &crate::process::Photo,
        _: &str,
    ) -> anyhow::Result<Option<crate::night_edit::Solved>> {
        Ok(None) // a bright sky
    }
    fn aurora_edit(
        &mut self,
        _: &crate::process::Photo,
        sidecar: &str,
        _: crate::aurora_edit::SkyColour,
    ) -> anyhow::Result<crate::aurora_edit::Solved> {
        let params = crate::aurora_edit::Params {
            ev: 1.0,
            wb: (2.4, 2.0),
            land: None,
        };
        Ok(crate::aurora_edit::Solved {
            xmp: crate::aurora_edit::build(sidecar, &params)?,
            params,
            reached: self.reached,
        })
    }
    fn write_edit(&mut self, p: &crate::process::Photo, _: &str) -> anyhow::Result<PathBuf> {
        Ok(p.sidecar.with_extension("edit.xmp"))
    }
    fn capture(&mut self, p: &crate::process::Photo) -> anyhow::Result<crate::exif::Capture> {
        let minute: f64 = p.raw.file_stem().unwrap().to_str().unwrap().parse()?;
        Ok(crate::exif::Capture {
            time: 86400.0 * 20000.0 + 21.0 * 3600.0 + 60.0 * minute,
            focal_mm: Some(14.0 + minute), // no panorama proposals
        })
    }
    fn edits_blocked(&mut self) -> anyhow::Result<Option<String>> {
        Ok(None)
    }
}

fn night_of(w: &mut ScenarioWorld, tags: &[Vec<String>]) {
    let photos = tags
        .iter()
        .enumerate()
        .map(|(i, t)| crate::process::Photo {
            raw: PathBuf::from(format!("/night/{}.ARW", i + 1)),
            sidecar: PathBuf::from(format!("/night/{}.ARW.xmp", i + 1)),
            altered: false,
            tags: t.clone(),
            wishes: Vec::new(),
        })
        .collect();
    w.night = Some((
        crate::process::Handover {
            darkroom_open: false,
            photos,
            night_colours: Vec::new(),
        },
        Vec::new(),
    ));
}

fn plan_night(w: &mut ScenarioWorld) {
    let mut tools = NightTools {
        reached: w.night_reached,
        night: w.night_bright,
    };
    let (h, plan) = w.night.as_mut().expect("a night");
    *plan = crate::process::plan(h, &mut tools);
}

#[given(expr = "a night of {int} aurora photos")]
fn night_of_n(w: &mut ScenarioWorld, n: usize) {
    night_of(w, &vec![Vec::new(); n]);
    plan_night(w);
}

#[then(expr = "photos {} of them get a comparison duplicate")]
fn picked_photos(w: &mut ScenarioWorld, picked: String) {
    let want: Vec<usize> = picked
        .split(',')
        .map(|x| x.trim().parse().unwrap())
        .collect();
    let (_, plan) = w.night.as_ref().expect("planned");
    let got: Vec<usize> = plan
        .iter()
        .enumerate()
        .filter(|(_, (_, s))| {
            s.iter()
                .any(|s| matches!(s, crate::process::Step::Duplicate { .. }))
        })
        .map(|(i, _)| i + 1)
        .collect();
    assert_eq!(got, want);
}

#[given(expr = "a night whose photos are tagged {string} and {string}")]
fn night_tagged(w: &mut ScenarioWorld, a: String, b: String) {
    night_of(w, &[vec![a], vec![b]]);
}

#[given("an aurora photo whose sky can't reach its target brightness")]
fn sky_unreachable(w: &mut ScenarioWorld) {
    w.night_reached = false;
    night_of(w, &[Vec::new()]);
}

#[when("the night's photos are processed")]
fn night_processed(w: &mut ScenarioWorld) {
    plan_night(w);
}

#[then("they get no comparison duplicates")]
fn no_comparisons(w: &mut ScenarioWorld) {
    let (_, plan) = w.night.as_ref().expect("planned");
    assert!(
        !plan.iter().any(|(_, s)| s
            .iter()
            .any(|s| matches!(s, crate::process::Step::Duplicate { .. }))),
        "comparison duplicates"
    );
}

// ---------------------------------------------------------------------------------------------
// US-21 — Night auto-edit
// ---------------------------------------------------------------------------------------------

#[given("an unedited night photo")]
fn unedited_night(w: &mut ScenarioWorld) {
    // stars over a summit cross, a thin strip of land
    day_photo(w, Some(("_DSC0906.ARW", 2018)));
}

#[given("a night photo the tool has edited")]
fn night_edited(w: &mut ScenarioWorld) {
    unedited_night(w);
    start_tool(w);
}

#[then("its edit has the night look")]
fn night_look(w: &mut ScenarioWorld) {
    let h = edit(w);
    for (op, name) in [
        ("cacorrect", "photoflow raw chromatic aberrations"),
        ("denoiseprofile", "photoflow chroma only"),
        ("denoiseprofile", "photoflow luma 0.7"),
        ("bilat", "photoflow clarity"),
        ("bilat", "photoflow clarity 2"),
        ("diffuse", "photoflow local contrast fine"),
        ("toneequal", "photoflow star punch"),
        ("tonecurve", "photoflow star brightness"),
        ("colorbalancergb", "photoflow sky tint"),
        ("agx", "photoflow AgX punchy"),
    ] {
        assert!(has_step(&h, op, name), "no {name}");
    }
}

#[then("its edit has a brightness step and a colour correction masked to the land")]
fn night_land_steps(w: &mut ScenarioWorld) {
    let h = edit(w);
    assert!(
        has_step(&h, "toneequal", "photoflow foreground brightness"),
        "no brightness step"
    );
    assert!(
        has_step(&h, "channelmixerrgb", "photoflow foreground colour"),
        "no colour correction"
    );
    let text = w.with("read the sidecar", |d| d.sidecar_text());
    assert!(text.contains("photoflow land"), "no land mask");
}

#[when("the tool looks at its sky")]
fn looks_at_sky(w: &mut ScenarioWorld) {
    let ctx = CLI
        .lock()
        .unwrap()
        .clone()
        .expect("needs darktable-cli (self-test only)");
    let raw = w.photo.clone().expect("a photo");
    let check = ctx.check.render(&raw).unwrap_or_else(|e| panic!("{e:#}"));
    w.sky_bright = Some(crate::night_edit::bright_sky(&check));
}

#[then(expr = "its sky counts as {word}")]
fn sky_counts_as(w: &mut ScenarioWorld, what: String) {
    let want = match what.as_str() {
        "bright" => true,
        "dark" => false,
        other => panic!("unknown: {other}"),
    };
    assert_eq!(w.sky_bright, Some(want));
}

#[given("a night photo with a bright sky")]
fn night_bright_sky(w: &mut ScenarioWorld) {
    w.night_bright = true;
    night_of(w, &[Vec::new()]);
}

#[then("the photo gets no automatic edit")]
fn no_automatic_edit(w: &mut ScenarioWorld) {
    let (_, plan) = w.night.as_ref().expect("planned");
    assert!(
        !plan.iter().any(|(_, s)| s
            .iter()
            .any(|s| matches!(s, crate::process::Step::Apply(_)))),
        "an edit was applied"
    );
}

#[given("a night photo without land")]
fn night_without_land(w: &mut ScenarioWorld) {
    aurora_without_land(w);
}

#[when("its night edit is built")]
fn night_edit_built(w: &mut ScenarioWorld) {
    // a render that already shows the sky at its target and nothing else to solve for
    let g = (crate::night_edit::SKY_TARGET) as f32;
    let mut render = |_: &str, _: u32| -> anyhow::Result<crate::aurora::Image> {
        Ok(crate::aurora::Image {
            width: 30,
            height: 20,
            rgb: vec![g; 30 * 20 * 3],
        })
    };
    let line = w.skyline.clone().expect("a skyline");
    let solved = crate::night_edit::solve(AURORA_IMPORT, &line, &mut render)
        .unwrap_or_else(|e| panic!("{e:#}"));
    w.aurora_xmp = Some(solved.xmp);
}

#[then("its edit has no steps for the land")]
fn no_land_steps(w: &mut ScenarioWorld) {
    let h = crate::sidecar::parse(w.aurora_xmp.as_ref().expect("built")).unwrap();
    assert!(
        !h.steps
            .iter()
            .any(|s| s.multi_name.starts_with("photoflow foreground")),
        "land steps without land"
    );
}

// ---------------------------------------------------------------------------------------------
// US-23 — Horizon line per photo
// ---------------------------------------------------------------------------------------------

#[given(expr = "the reference photo {word} from {int}")]
fn reference_photo(w: &mut ScenarioWorld, file: String, year: u16) {
    reference_night_photo(w, &file, year);
}

#[when("the tool looks for the horizon")]
fn looks_for_horizon(w: &mut ScenarioWorld) {
    let ctx = CLI
        .lock()
        .unwrap()
        .clone()
        .expect("needs darktable-cli (self-test only)");
    let finder = match ctx.horizon.get() {
        Some(f) => f,
        None => {
            let f = (ctx.make_horizon)().unwrap_or_else(|e| panic!("sky model: {e:#}"));
            let _ = ctx.horizon.set(f);
            ctx.horizon.get().unwrap()
        }
    };
    let raw = w.photo.clone().expect("a photo");
    let (line, _) = finder.find(&raw).unwrap_or_else(|e| panic!("{e:#}"));
    w.skyline = Some(line);
}

fn about(what: &str, got: Option<f32>, want: f32) {
    let got = got.unwrap_or_else(|| panic!("no {what}"));
    assert!(
        (got - want).abs() <= 0.05,
        "{what} at {got:.2}, expected about {want:.2}"
    );
}

#[then(expr = "the land starts at about {float} of the frame height")]
fn land_starts_at(w: &mut ScenarioWorld, middle: f32) {
    let line = w.skyline.as_ref().expect("looked for the horizon");
    assert!(line.has_land(), "no land found");
    about("the land", line.middle(), middle);
}

#[then(expr = "the skyline reaches up to about {float}")]
fn skyline_top(w: &mut ScenarioWorld, top: f32) {
    let line = w.skyline.as_ref().expect("looked for the horizon");
    about("the skyline's top", line.extent().map(|e| e.0), top);
}

// ---------------------------------------------------------------------------------------------
// US-12 — Panorama sets
// ---------------------------------------------------------------------------------------------

fn list(s: &str) -> Vec<f64> {
    s.split(',')
        .map(|x| x.trim().parse().expect("a number"))
        .collect()
}

#[given(expr = "photos taken {} seconds apart with focal lengths {}")]
fn shots_apart(w: &mut ScenarioWorld, gaps: String, focal: String) {
    let (gaps, focal) = (list(&gaps), list(&focal));
    let mut t = 0.0;
    w.shots = focal
        .iter()
        .enumerate()
        .map(|(i, &f)| {
            if i > 0 {
                t += gaps[i - 1];
            }
            crate::panorama::Shot {
                name: format!("_DSC{:04}", i + 1),
                time: t,
                focal_mm: Some(f),
                excluded: false,
            }
        })
        .collect();
}

#[then(regex = r"^the tool proposes (no set|\w+ sets? of \d+)$")]
fn proposes(w: &mut ScenarioWorld, what: String) {
    let words = |n: &str| match n {
        "one" => 1,
        "two" => 2,
        "three" => 3,
        other => other.parse().expect("a count"),
    };
    let expected: Vec<usize> = match what.split_whitespace().collect::<Vec<_>>()[..] {
        ["no", "set"] => vec![],
        [k, "set" | "sets", "of", n] => vec![words(n); words(k)],
        _ => panic!("unknown: {what}"),
    };
    assert_eq!(w.proposal_sizes.as_ref().expect("processed"), &expected);
}

fn first_stem(photos: &[PathBuf]) -> String {
    let mut names: Vec<String> = photos
        .iter()
        .map(|p| p.file_stem().unwrap().to_string_lossy().to_string())
        .collect();
    names.sort();
    names.remove(0)
}

fn folder_tags(w: &mut ScenarioWorld, photos: &[PathBuf]) -> Vec<Vec<String>> {
    photos
        .iter()
        .map(|p| w.with("read tags", |d| d.tags_of(p)))
        .collect()
}

#[given("three photos in a folder")]
fn three_photos(w: &mut ScenarioWorld) {
    w.folder = w.with("import a folder without the tool", |d| d.old_folder(3));
}

#[when("I select them and mark them as a panorama set")]
fn mark_selected(w: &mut ScenarioWorld) {
    let f = w.folder.clone();
    w.with("select", |d| d.select(&f));
    w.with("mark as a set", |d| d.pano("mark"));
}

#[then("all three carry the set tag named after the first of them")]
fn set_tag_on_all(w: &mut ScenarioWorld) {
    let f = w.folder.clone();
    let tag = format!("{}{}", crate::panorama::SET_TAG, first_stem(&f));
    for tags in folder_tags(w, &f) {
        assert!(tags.contains(&tag), "no {tag}: {tags:?}");
    }
}

#[given("a folder with photos taken in quick succession")]
fn quick_succession(w: &mut ScenarioWorld) {
    w.folder = w.with("import a folder without the tool", |d| d.old_folder(3));
}

#[then(expr = "the open step {string} lists them")]
fn open_step_lists_them(w: &mut ScenarioWorld, name: String) {
    let tag = format!("{}{name}", crate::process::OPEN_TAG);
    if let Some((_, plan)) = &w.night {
        for (photo, steps) in plan {
            assert!(
                steps.contains(&crate::process::Step::Tag(tag.clone())),
                "{} not on the open step {name:?}",
                photo.display()
            );
        }
        return;
    }
    let f = w.folder.clone();
    let tag = format!("{}{name}", crate::process::OPEN_TAG);
    for tags in folder_tags(w, &f) {
        assert!(tags.contains(&tag), "no open step {name:?}: {tags:?}");
    }
}

#[given("a folder with a panorama set I marked")]
fn folder_with_set(w: &mut ScenarioWorld) {
    w.folder = w.with("import a folder without the tool", |d| d.old_folder(3));
    mark_selected(w);
}

fn no_proposal(w: &mut ScenarioWorld) {
    let f = w.folder.clone();
    for tags in folder_tags(w, &f) {
        assert!(
            !tags
                .iter()
                .any(|t| t.starts_with(crate::panorama::PROPOSAL_TAG)),
            "proposed: {tags:?}"
        );
    }
}

#[then("the tool proposes no set for its photos")]
fn no_set_for_its(w: &mut ScenarioWorld) {
    no_proposal(w);
}

#[then("the tool proposes no set for these photos")]
fn no_set_for_these(w: &mut ScenarioWorld) {
    no_proposal(w);
}

fn proposed_set(w: &mut ScenarioWorld, n: usize) {
    w.folder = w.with("import a folder without the tool", |d| d.old_folder(n));
    let f = w.folder.clone();
    w.with("start the tool", |d| d.start_tool_on(&f));
}

#[given("a proposed set")]
fn a_proposed_set(w: &mut ScenarioWorld) {
    proposed_set(w, 3);
}

#[given("a proposed set of four photos")]
fn proposed_four(w: &mut ScenarioWorld) {
    proposed_set(w, 4);
}

fn choose(w: &mut ScenarioWorld) {
    let tag = format!(
        "{}{}",
        crate::panorama::PROPOSAL_TAG,
        first_stem(&w.folder.clone())
    );
    w.with("choose the proposal", |d| d.pano(&format!("choose:{tag}")));
}

#[when("I choose it in the to-do panel")]
fn choose_it(w: &mut ScenarioWorld) {
    choose(w);
}

#[then("darktable selects exactly its photos")]
fn selects_exactly(w: &mut ScenarioWorld) {
    let mut got = w.with("read the selection", |d| d.selection());
    let mut want = w.folder.clone();
    got.sort();
    want.sort();
    assert_eq!(got, want);
}

#[when("I choose it, remove one photo from the selection and confirm")]
fn choose_trim_confirm(w: &mut ScenarioWorld) {
    choose(w);
    let three = w.folder[..3].to_vec();
    w.with("select", |d| d.select(&three));
    w.with("confirm", |d| d.pano("confirm"));
}

#[then("the three selected photos carry the same set tag")]
fn three_same_set(w: &mut ScenarioWorld) {
    let three = w.folder[..3].to_vec();
    let tag = format!("{}{}", crate::panorama::SET_TAG, first_stem(&three));
    for tags in folder_tags(w, &three) {
        assert!(tags.contains(&tag), "no {tag}: {tags:?}");
    }
}

#[then("the fourth photo carries no set or proposal tag")]
fn fourth_free(w: &mut ScenarioWorld) {
    let fourth = w.folder[3].clone();
    let tags = w.with("read tags", |d| d.tags_of(&fourth));
    assert!(
        !tags.iter().any(|t| t.starts_with("photoflow|panorama")),
        "still: {tags:?}"
    );
}

#[then(expr = "the open step {string} no longer lists them")]
fn open_step_gone(w: &mut ScenarioWorld, name: String) {
    let f = w.folder.clone();
    let tag = format!("{}{name}", crate::process::OPEN_TAG);
    for tags in folder_tags(w, &f) {
        assert!(!tags.contains(&tag), "still listed: {tags:?}");
    }
}

#[when("I choose it and reject it")]
fn choose_reject(w: &mut ScenarioWorld) {
    choose(w);
    w.with("reject", |d| d.pano("reject"));
}

#[when("the photos are processed again")]
fn processed_again(w: &mut ScenarioWorld) {
    let f = w.folder.clone();
    w.with("start the tool", |d| d.start_tool_on(&f));
}

// ---------------------------------------------------------------------------------------------
// US-8 — Only touch what was handed over
// ---------------------------------------------------------------------------------------------

#[given("a photo that darktable reports as unedited")]
fn unedited(w: &mut ScenarioWorld) {
    w.with("import a photo", |d| d.unedited());
}

#[given("a photo I edited by hand")]
fn edited_by_hand(w: &mut ScenarioWorld) {
    w.with("edit a photo by hand", |d| {
        d.unedited()?;
        d.change_in_darkroom(Change::Exposure)?;
        d.leave_darkroom()
    });
}

#[given("a photo the tool has edited")]
fn edited_by_tool(w: &mut ScenarioWorld) {
    w.with("hand over the tool's edit", |d| {
        d.unedited()?;
        d.tool_edit()
    });
}

#[given("I have another photo open in the darkroom")]
fn other_photo_in_darkroom(w: &mut ScenarioWorld) {
    w.with("open another photo in the darkroom", |d| {
        d.open_other_photo_in_darkroom()
    });
}

#[when(expr = "I {} in the darkroom")]
fn change_in_darkroom(w: &mut ScenarioWorld, what: String) {
    let change = match what.as_str() {
        "change the exposure" => Change::Exposure,
        "switch a module on" => Change::ModuleOn,
        "switch a module off" => Change::ModuleOff,
        "draw a mask on a module" => Change::Mask,
        "only look at it" => Change::Nothing,
        other => panic!("unknown change: {other}"),
    };
    w.with(&what, |d| d.change_in_darkroom(change));
}

#[when("I undo that change")]
fn undo(w: &mut ScenarioWorld) {
    w.with("undo", |d| d.undo());
}

#[when("I leave the darkroom")]
fn leave(w: &mut ScenarioWorld) {
    w.with("leave the darkroom", |d| d.leave_darkroom());
}

#[when("I apply a style to it in the lighttable")]
fn apply_style(w: &mut ScenarioWorld) {
    w.with("apply a style", |d| d.apply_style_in_lighttable());
}

#[when("I compress its history stack")]
fn compress(w: &mut ScenarioWorld) {
    w.with("compress the history", |d| d.compress_history());
}

#[given("I import a folder of new photos")]
fn import_new(w: &mut ScenarioWorld) {
    w.processed_before = w.with("list processed photos", |d| d.processed());
    w.folder = w.with("import a folder", |d| d.import_new_folder(3));
}

#[given("a folder with photos imported last year")]
fn old_folder(w: &mut ScenarioWorld) {
    w.folder = w.with("import a folder without the tool", |d| d.old_folder(4));
    w.processed_before = w.with("list processed photos", |d| d.processed());
}

#[when("I select two of them and start the tool")]
fn start_on_two(w: &mut ScenarioWorld) {
    let two = w.folder[1..3].to_vec();
    w.with("start the tool", |d| d.start_tool_on(&two));
    w.folder = two;
}

/// The photos processed since the scenario's action, compared with the expected ones.
fn assert_processed_exactly(w: &mut ScenarioWorld) {
    let now = w.with("list processed photos", |d| d.processed());
    let mut new: Vec<&PathBuf> = now
        .iter()
        .filter(|p| !w.processed_before.contains(p))
        .collect();
    let mut expected: Vec<&PathBuf> = w.folder.iter().collect();
    new.sort();
    expected.sort();
    assert_eq!(new, expected, "processed photos");
}

#[then("the tool processes exactly these photos")]
fn processes_these(w: &mut ScenarioWorld) {
    assert_processed_exactly(w);
}

#[then("the tool processes only the two selected photos")]
fn processes_two(w: &mut ScenarioWorld) {
    assert_processed_exactly(w);
}

#[given("the tool has processed a folder")]
fn processed_folder(w: &mut ScenarioWorld) {
    w.folder = w.with("import a folder", |d| d.import_new_folder(2));
    let folder = w.folder.clone();
    w.edits_before = w.with("read the edits", |d| d.edits(&folder));
}

#[when("I start the tool on the same folder again")]
fn again(w: &mut ScenarioWorld) {
    let folder = w.folder.clone();
    w.with("start the tool", |d| d.start_tool_on(&folder));
}

#[then("no photo's edit changes")]
fn nothing_changed(w: &mut ScenarioWorld) {
    let folder = w.folder.clone();
    let now = w.with("read the edits", |d| d.edits(&folder));
    assert!(
        w.edits_before.iter().all(|(fp, _)| !fp.is_empty()),
        "the folder wasn't edited: {:?}",
        w.edits_before
    );
    assert_eq!(now, w.edits_before, "edits or tags changed");
}

#[then("the tool may edit it")]
fn may_edit(w: &mut ScenarioWorld) {
    let s = w.with("ask the tool", |d| d.edit_state());
    assert!(s.may_edit(), "the tool may not edit it: {s:?}");
}

#[then(expr = "the tool leaves it alone and reports {string}")]
fn leaves_alone(w: &mut ScenarioWorld, report: String) {
    let s = w.with("ask the tool", |d| d.edit_state());
    assert!(!s.may_edit(), "the tool would edit it: {s:?}");
    assert_eq!(s.report(), Some(report.as_str()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_narrows_the_selection() {
        assert_eq!(count(Selection::DarktableCli, Some("night sky")), 2);
        assert_eq!(count(Selection::Darktable, Some("night sky")), 0);
        assert_eq!(count(Selection::Darktable, Some("SECOND RUN")), 1);
        assert!(count(Selection::Darktable, Some("us-09")) > 5);
        assert_eq!(
            count(Selection::Darktable, Some("no scenario is called this")),
            0
        );
        assert!(count(Selection::Darktable, None) >= count(Selection::Darktable, Some("us-08")));
    }
}

#[given(expr = "I gave it the tag {string}, {int} stars and a red colour label")]
fn gave_metadata(w: &mut ScenarioWorld, tag: String, stars: u8) {
    w.with("tag the photo", |d| d.tag(&tag));
    w.with("rate and label the photo", |d| d.meta(Some((stars, true))));
}

#[when("the tool edits it")]
fn tool_edits_it(w: &mut ScenarioWorld) {
    start_tool(w);
}

#[then(expr = "it still carries the tag {string}, {int} stars and a red colour label")]
fn still_metadata(w: &mut ScenarioWorld, tag: String, stars: u8) {
    let tags = w.with("read the tags", |d| d.tags());
    assert!(
        tags.iter()
            .any(|t| t.starts_with(crate::edit_state::EDIT_TAG_PREFIX)),
        "the tool didn't edit it: {tags:?}"
    );
    assert!(tags.contains(&tag), "lost {tag}: {tags:?}");
    assert_eq!(
        w.with("read rating and label", |d| d.meta(None)),
        (stars, true)
    );
}

// ---------------------------------------------------------------------------------------------
// US-13 — Stitch panoramas
// ---------------------------------------------------------------------------------------------

/// Two photos of the Fløya folder (January 2026) proposed as a set.
fn proposed_from(w: &mut ScenarioWorld, files: &[&str]) {
    w.folder = w.with("import the photos", |d| d.folder_from(files, 2026));
    let f = w.folder.clone();
    let name = first_stem(&f);
    tag_photos(w, &f, &format!("{}{name}", crate::panorama::PROPOSAL_TAG));
    tag_photos(w, &f, &open_tag(crate::panorama::OPEN_STEP));
}

#[given("a proposed set of two overlapping photos")]
fn proposed_overlapping(w: &mut ScenarioWorld) {
    proposed_from(w, &["_DSC8266.ARW", "_DSC8267.ARW"]);
}

#[given("a proposed set of two photos that don't overlap")]
fn proposed_apart(w: &mut ScenarioWorld) {
    // the city and the fjord: no overlap (hugin finds two image groups)
    proposed_from(w, &["_DSC8269.ARW", "_DSC8282.ARW"]);
}

#[when(expr = "I choose it and press {string}")]
fn choose_it_press(w: &mut ScenarioWorld, button: String) {
    choose(w);
    press(w, &button);
}

fn panorama_file(w: &ScenarioWorld, name: &str) -> PathBuf {
    w.folder[0].parent().expect("a folder").join(name)
}

#[then(
    expr = "the folder has the panorama {string}, in darktable with the tags {string} and {string}"
)]
fn has_panorama(w: &mut ScenarioWorld, name: String, a: String, b: String) {
    let file = panorama_file(w, &name);
    assert!(file.is_file(), "no {}", file.display());
    let tags = w.with("read tags", |d| d.tags_of(&file));
    for t in [a, b] {
        assert!(tags.contains(&t), "no {t}: {tags:?}");
    }
}

#[then(expr = "both photos carry the tag {string}")]
fn both_carry(w: &mut ScenarioWorld, tag: String) {
    for i in 0..2 {
        assert!(carries(w, i, &tag), "photo {i}: no {tag}");
    }
}

#[then("no rendered parts are left")]
fn no_parts_left(w: &mut ScenarioWorld) {
    let left = w.with("look for the parts", |d| d.stitch_folders());
    assert!(left.is_empty(), "left: {left:?}");
}

#[then(expr = "the open step {string} lists both photos")]
fn lists_both(w: &mut ScenarioWorld, name: String) {
    for i in 0..2 {
        assert!(carries(w, i, &open_tag(&name)), "photo {i}: not listed");
    }
}

#[then("the folder has no panorama")]
fn no_panorama(w: &mut ScenarioWorld) {
    let dir = w.folder[0].parent().expect("a folder").to_path_buf();
    let tifs: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "tif"))
        .collect();
    assert!(tifs.is_empty(), "{tifs:?}");
}

#[given("a panorama the tool has stitched in the day look")]
fn stitched_day(w: &mut ScenarioWorld) {
    proposed_overlapping(w);
    choose(w);
    press(w, "confirm and stitch");
    let file = panorama_file(w, "_DSC8266 - _DSC8267.tif");
    w.picture = Some(std::fs::read(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display())));
    w.with("the panorama", |d| d.use_photo(&file));
}

#[when("I select the first panorama")]
fn select_first_panorama(w: &mut ScenarioWorld) {
    let photo = w.with("the panorama", |d| d.current_photo());
    let p = photo.to_string_lossy().to_string();
    w.with("show its folder", |d| d.todo("show", &p));
    w.with("select", |d| d.todo("select", &p));
    // the panel looks at the selection three times a second, not while the tool's plan is
    // applied and for two seconds after
    std::thread::sleep(std::time::Duration::from_millis(2500));
}

#[then("the first panorama is unchanged")]
fn first_unchanged(w: &mut ScenarioWorld) {
    let file = panorama_file(w, "_DSC8266 - _DSC8267.tif");
    let now = std::fs::read(&file).expect("the first panorama");
    assert!(Some(now) == w.picture, "the first panorama changed");
}

// ---------------------------------------------------------------------------------------------
// US-14 — To-do panel in darktable
// ---------------------------------------------------------------------------------------------

#[given("a folder of three photos")]
fn folder_of_three(w: &mut ScenarioWorld) {
    w.folder = w.with("import a folder without the tool", |d| d.old_folder(3));
}

fn open_tag(step: &str) -> String {
    format!("{}{step}", crate::process::OPEN_TAG)
}

fn tag_photos(w: &mut ScenarioWorld, photos: &[PathBuf], tag: &str) {
    for p in photos {
        w.with("tag a photo", |d| d.tag_photo(p, tag));
    }
}

#[given(expr = "the open step {string} lists two of them and {string} the third")]
fn steps_two_and_one(w: &mut ScenarioWorld, a: String, b: String) {
    let f = w.folder.clone();
    tag_photos(w, &f[..2], &open_tag(&a));
    tag_photos(w, &f[2..], &open_tag(&b));
}

#[given(expr = "the open step {string} lists two of them and the third is a comparison duplicate")]
fn step_two_and_comparison(w: &mut ScenarioWorld, a: String) {
    let f = w.folder.clone();
    tag_photos(w, &f[..2], &open_tag(&a));
    let dup = format!("{}blue-violet", crate::nights::COMPARISON_TAG);
    tag_photos(w, &f[2..], &dup);
}

#[then("darktable shows all three photos of the folder")]
fn shows_three(w: &mut ScenarioWorld) {
    let mut want = w.folder.clone();
    want.sort();
    let mut shown: Vec<PathBuf> = w
        .with("read the collection", |d| d.todo("collection", ""))
        .split('\u{1f}')
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .collect();
    shown.sort();
    assert_eq!(shown, want, "shown");
}

#[given(expr = "the open step {string} lists all three")]
fn step_all_three(w: &mut ScenarioWorld, a: String) {
    let f = w.folder.clone();
    tag_photos(w, &f, &open_tag(&a));
}

#[given(expr = "the first photo carries the tag {string}")]
fn first_carries(w: &mut ScenarioWorld, tag: String) {
    let f = w.folder.clone();
    tag_photos(w, &f[..1], &tag);
}

fn show_folder(w: &mut ScenarioWorld) -> String {
    let first = w.folder[0].to_string_lossy().to_string();
    w.with("show the folder in the to-do panel", |d| {
        d.todo("show", &first)
    })
}

#[when("I look at the to-do panel")]
fn look_at_panel(w: &mut ScenarioWorld) {
    w.todo_summary = Some(show_folder(w));
}

fn summary_lines(s: &str) -> Vec<(String, usize)> {
    s.lines()
        .filter(|l| *l != "done" && !l.starts_with("unprocessed\t"))
        .map(|l| {
            let (n, c) = l.rsplit_once('\t').expect("<step>\t<count>");
            (n.to_string(), c.parse().expect("a count"))
        })
        .collect()
}

#[then(expr = "it lists {string} with {int} photos and {string} with {int} photo")]
fn panel_lists(w: &mut ScenarioWorld, a: String, na: usize, b: String, nb: usize) {
    let got = summary_lines(w.todo_summary.as_deref().expect("the panel"));
    let mut want = vec![(a, na), (b, nb)];
    want.sort();
    assert_eq!(got, want);
}

#[then("it shows the folder as done")]
fn panel_done(w: &mut ScenarioWorld) {
    assert_eq!(w.todo_summary.as_deref(), Some("done"));
}

#[then("it shows the folder as not processed yet")]
fn panel_not_processed(w: &mut ScenarioWorld) {
    assert_eq!(w.todo_summary.as_deref(), Some("not processed"));
}

#[then(expr = "it shows the folder as done, with {int} photo not processed")]
fn panel_done_partly(w: &mut ScenarioWorld, n: usize) {
    assert_eq!(
        w.todo_summary.as_deref(),
        Some(format!("done\nunprocessed\t{n}").as_str())
    );
}

fn classified_day(w: &mut ScenarioWorld, n: usize) {
    let f = w.folder[..n].to_vec();
    tag_photos(w, &f, &format!("{}day", crate::process::CLASS_TAG));
}

#[given("the tool has processed all three")]
fn processed_all(w: &mut ScenarioWorld) {
    classified_day(w, 3);
}

#[given("the tool has processed two of them")]
fn processed_two(w: &mut ScenarioWorld) {
    classified_day(w, 2);
}

fn choose_step(w: &mut ScenarioWorld, step: &str) {
    show_folder(w);
    w.with("choose a step", |d| d.todo("choose", step));
}

#[when(expr = "I choose {string} in the to-do panel")]
fn choose_in_panel(w: &mut ScenarioWorld, name: String) {
    choose_step(w, &name);
}

#[then("darktable shows only those two photos of the folder, selected")]
fn shows_two(w: &mut ScenarioWorld) {
    let mut want = w.folder[..2].to_vec();
    want.sort();
    let mut shown: Vec<PathBuf> = w
        .with("read the collection", |d| d.todo("collection", ""))
        .split('\u{1f}')
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .collect();
    shown.sort();
    assert_eq!(shown, want, "shown");
    let mut sel = w.with("read the selection", |d| d.selection());
    sel.sort();
    assert_eq!(sel, want, "selected");
}

#[then("the to-do panel still lists both steps")]
fn still_both(w: &mut ScenarioWorld) {
    let s = w.with("read the panel", |d| d.todo("summary", ""));
    assert_eq!(summary_lines(&s).len(), 2, "{s:?}");
}

fn press(w: &mut ScenarioWorld, button: &str) {
    w.with("press a button", |d| d.todo("press", button));
}

#[when(expr = "I choose {string}, keep one of its photos selected and press {string}")]
fn choose_keep_press(w: &mut ScenarioWorld, name: String, button: String) {
    choose_step(w, &name);
    let first = w.folder[..1].to_vec();
    w.with("select", |d| d.todo("select", &first[0].to_string_lossy()));
    press(w, &button);
}

#[when(expr = "I choose {string} and press {string}")]
fn choose_press(w: &mut ScenarioWorld, name: String, button: String) {
    choose_step(w, &name);
    press(w, &button);
}

#[when(expr = "I select the first photo and press {string}")]
fn select_first_press(w: &mut ScenarioWorld, button: String) {
    show_folder(w);
    let first = w.folder[0].to_string_lossy().to_string();
    w.with("select", |d| d.todo("select", &first));
    press(w, &button);
}

#[when("I select the first photo")]
fn select_first(w: &mut ScenarioWorld) {
    show_folder(w);
    let first = w.folder[0].to_string_lossy().to_string();
    w.with("select", |d| d.todo("select", &first));
}

#[when("I select the first two photos")]
fn select_first_two(w: &mut ScenarioWorld) {
    show_folder(w);
    let two = w.folder[..2].to_vec();
    w.with("select", |d| d.select(&two));
    // the panel looks at the selection three times a second
    std::thread::sleep(std::time::Duration::from_millis(800));
}

/// What the panel shows for the selected photos: its line, the buttons that can be pressed.
fn buttons(w: &mut ScenarioWorld) -> (String, String) {
    let text = w.with("read the panel", |d| d.todo("buttons", ""));
    let (line, active) = text.split_once('\n').unwrap_or((&text, ""));
    (line.to_string(), active.to_string())
}

#[then(expr = "the panel shows {string}")]
fn panel_shows(w: &mut ScenarioWorld, want: String) {
    assert_eq!(buttons(w).0, want);
}

#[then(expr = "only the buttons {string} can be pressed")]
fn only_buttons(w: &mut ScenarioWorld, want: String) {
    let sorted = |list: &str| {
        let mut v: Vec<String> = list.split(", ").map(str::to_string).collect();
        v.sort();
        v.join(", ")
    };
    assert_eq!(sorted(&buttons(w).1), sorted(&want));
}

#[when(expr = "I select it and press {string}")]
fn select_it_press(w: &mut ScenarioWorld, button: String) {
    let photo = w.with("the photo under test", |d| d.current_photo());
    let p = photo.to_string_lossy().to_string();
    w.with("show its folder", |d| d.todo("show", &p));
    w.with("select", |d| d.todo("select", &p));
    press(w, &button);
}

fn its_tags(w: &mut ScenarioWorld) -> Vec<String> {
    let photo = w.with("the photo under test", |d| d.current_photo());
    w.with("read tags", |d| d.tags_of(&photo))
}

#[then(expr = "it carries the tag {string}")]
fn it_carries(w: &mut ScenarioWorld, tag: String) {
    let tags = its_tags(w);
    assert!(tags.contains(&tag), "no {tag}: {tags:?}");
}

#[then(expr = "it doesn't carry the tag {string}")]
fn it_doesnt_carry(w: &mut ScenarioWorld, tag: String) {
    let tags = its_tags(w);
    assert!(!tags.contains(&tag), "still {tag}: {tags:?}");
}

#[given(expr = "the first photo carries the tags {string}")]
fn first_carries_tags(w: &mut ScenarioWorld, tags: String) {
    let f = w.folder[..1].to_vec();
    for t in tags.split('+') {
        tag_photos(w, &f, t);
    }
}

#[given(expr = "the second photo carries the tag {string}")]
fn second_carries(w: &mut ScenarioWorld, tag: String) {
    let f = w.folder[1..2].to_vec();
    tag_photos(w, &f, &tag);
}

#[then(expr = "the first photo carries none of the tags {string}")]
fn first_carries_none(w: &mut ScenarioWorld, tags: String) {
    let p = w.folder[0].clone();
    let now = w.with("read tags", |d| d.tags_of(&p));
    for t in tags.split('+') {
        assert!(!now.iter().any(|n| n == t), "still {t}: {now:?}");
    }
}

#[then(expr = "the second photo still carries the tag {string}")]
fn second_still_carries(w: &mut ScenarioWorld, tag: String) {
    assert!(carries(w, 1, &tag), "no {tag}");
}

#[then("darktable shows only the other photo of the step")]
fn shows_other(w: &mut ScenarioWorld) {
    let shown: Vec<PathBuf> = w
        .with("read the collection", |d| d.todo("collection", ""))
        .split('\u{1f}')
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .collect();
    assert_eq!(shown, w.folder[1..2].to_vec(), "shown");
}

#[then(expr = "the open step {string} lists only the other photo")]
fn lists_only_other(w: &mut ScenarioWorld, name: String) {
    let f = w.folder.clone();
    let tags = folder_tags(w, &f[..2]);
    let tag = open_tag(&name);
    assert!(!tags[0].contains(&tag), "still listed: {:?}", tags[0]);
    assert!(tags[1].contains(&tag), "no longer listed: {:?}", tags[1]);
}

fn carries(w: &mut ScenarioWorld, i: usize, tag: &str) -> bool {
    let p = w.folder[i].clone();
    w.with("read tags", |d| d.tags_of(&p))
        .iter()
        .any(|t| t == tag)
}

#[then(expr = "the third photo carries the tag {string}")]
fn third_carries(w: &mut ScenarioWorld, tag: String) {
    assert!(carries(w, 2, &tag), "no {tag}");
}

#[then(expr = "that photo carries the tag {string}")]
fn that_carries(w: &mut ScenarioWorld, tag: String) {
    assert!(carries(w, 0, &tag), "no {tag}");
}

#[then(expr = "the first photo carries the tag {string} and not {string}")]
fn first_carries_not(w: &mut ScenarioWorld, tag: String, not: String) {
    assert!(carries(w, 0, &tag), "no {tag}");
    assert!(!carries(w, 0, &not), "still {not}");
}

fn started_on(w: &mut ScenarioWorld, photos: &[PathBuf]) {
    let mut got: Vec<String> = w
        .with("read the last hand-over", |d| d.todo("started", ""))
        .split('\u{1f}')
        .filter(|p| !p.is_empty())
        .map(|p| p.trim_end_matches(".xmp").to_string())
        .collect();
    got.sort();
    let mut want: Vec<String> = photos.iter().map(|p| p.to_string_lossy().into()).collect();
    want.sort();
    assert_eq!(got, want);
}

#[then("the tool has been started on the third photo")]
fn started_third(w: &mut ScenarioWorld) {
    let f = w.folder[2..].to_vec();
    started_on(w, &f);
}

#[then("the tool has been started on the first photo")]
fn started_first(w: &mut ScenarioWorld) {
    let f = w.folder[..1].to_vec();
    started_on(w, &f);
}

#[then(expr = "all three photos carry the tag {string}")]
fn all_three_carry(w: &mut ScenarioWorld, tag: String) {
    for i in 0..3 {
        assert!(carries(w, i, &tag), "photo {}: no {tag}", i + 1);
    }
}

#[then(expr = "the first two photos carry the tag {string}")]
fn first_two_carry(w: &mut ScenarioWorld, tag: String) {
    for i in 0..2 {
        assert!(carries(w, i, &tag), "photo {}: no {tag}", i + 1);
    }
}

#[then(expr = "the third photo doesn't carry the tag {string}")]
fn third_doesnt_carry(w: &mut ScenarioWorld, tag: String) {
    assert!(!carries(w, 2, &tag), "still {tag}");
}

#[then("the tool has been started on the first two photos")]
fn started_first_two(w: &mut ScenarioWorld) {
    let f = w.folder[..2].to_vec();
    started_on(w, &f);
}

#[then("the night colour of the second photo has been handed over with it")]
fn handed_night_colour(w: &mut ScenarioWorld) {
    let got: Vec<PathBuf> = w
        .with("read the last hand-over", |d| d.todo("night_colours", ""))
        .split('\u{1f}')
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .collect();
    assert_eq!(got, w.folder[1..2].to_vec());
}

#[then("the tool has been started on all three photos")]
fn started_all(w: &mut ScenarioWorld) {
    let f = w.folder.clone();
    started_on(w, &f);
}

// ---------------------------------------------------------------------------------------------
// US-15 — Status across the collection
// ---------------------------------------------------------------------------------------------

fn new_roll(w: &mut ScenarioWorld) -> Vec<PathBuf> {
    let roll = w.with("import a folder without the tool", |d| d.old_folder(3));
    w.rolls.push(roll.clone());
    roll
}

#[given(expr = "a first film roll whose open step {string} lists two photos and {string} one")]
fn first_roll(w: &mut ScenarioWorld, a: String, b: String) {
    let r = new_roll(w);
    tag_photos(w, &r[..2], &open_tag(&a));
    tag_photos(w, &r[2..], &open_tag(&b));
}

#[given(expr = "a second film roll whose open step {string} lists one photo")]
fn second_roll(w: &mut ScenarioWorld, a: String) {
    let r = new_roll(w);
    tag_photos(w, &r[..1], &open_tag(&a));
}

#[given("a third film roll without open steps")]
fn third_roll(w: &mut ScenarioWorld) {
    new_roll(w);
}

fn roll_index(which: &str) -> usize {
    match which {
        "first" => 0,
        "second" => 1,
        "third" => 2,
        other => panic!("unknown film roll {other}"),
    }
}

fn roll_dir(w: &ScenarioWorld, which: &str) -> String {
    w.rolls[roll_index(which)][0]
        .parent()
        .unwrap()
        .to_string_lossy()
        .to_string()
}

#[when(expr = "I look at the to-do panel on the {word} film roll")]
fn look_on_roll(w: &mut ScenarioWorld, which: String) {
    w.folder = w.rolls[roll_index(&which)].clone();
    w.todo_summary = Some(show_folder(w));
}

/// The panel's list of other film rolls: folder → (steps, photos).
fn others(w: &mut ScenarioWorld) -> std::collections::HashMap<String, (usize, usize)> {
    w.with("read the other film rolls", |d| d.todo("others", ""))
        .lines()
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            (
                f[0].to_string(),
                (f[1].parse().unwrap(), f[2].parse().unwrap()),
            )
        })
        .collect()
}

#[then(expr = "it lists the {word} film roll with {int} step(s) and {int} photo(s)")]
fn lists_roll(w: &mut ScenarioWorld, which: String, steps: usize, photos: usize) {
    let dir = roll_dir(w, &which);
    assert_eq!(others(w).get(&dir), Some(&(steps, photos)), "{dir}");
}

#[then(expr = "it doesn't list the {word} film roll")]
fn not_lists_roll(w: &mut ScenarioWorld, which: String) {
    let dir = roll_dir(w, &which);
    assert!(!others(w).contains_key(&dir), "listed: {dir}");
}

#[when(expr = "I click the {word} film roll in the list")]
fn click_roll(w: &mut ScenarioWorld, which: String) {
    let dir = roll_dir(w, &which);
    w.with("open the film roll", |d| d.todo("open_film", &dir));
    w.folder = w.rolls[roll_index(&which)].clone();
}

#[then(expr = "darktable shows the {word} film roll")]
fn shows_roll(w: &mut ScenarioWorld, which: String) {
    let mut want = w.rolls[roll_index(&which)].clone();
    want.sort();
    let mut shown: Vec<PathBuf> = w
        .with("read the collection", |d| d.todo("collection", ""))
        .split('\u{1f}')
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .collect();
    shown.sort();
    assert_eq!(shown, want);
}

#[then(expr = "the to-do panel lists {string} with {int} photos and {string} with {int} photo")]
fn panel_lists_now(w: &mut ScenarioWorld, a: String, na: usize, b: String, nb: usize) {
    w.todo_summary = Some(w.with("read the panel", |d| d.todo("summary", "")));
    panel_lists(w, a, na, b, nb);
}

// ---------------------------------------------------------------------------------------------
// US-25 — Status in the terminal
// ---------------------------------------------------------------------------------------------

/// The photo root of the US-25 examples.
const STATUS_ROOT: &str = "/photos";

#[given("darktable's library holds these photos:")]
fn library_holds(w: &mut ScenarioWorld, step: &gherkin::Step) {
    let table = step.table.as_ref().expect("a table");
    let col = |name: &str| table.rows[0].iter().position(|h| h == name);
    let (folder, photo, tags) = (
        col("folder").unwrap(),
        col("photo").unwrap(),
        col("tags").unwrap(),
    );
    let taken = col("taken");
    for row in table.rows.iter().skip(1) {
        let dir = format!("{STATUS_ROOT}/{}", row[folder]);
        let id: i64 = row[photo].parse().expect("a photo number");
        let when = taken.filter(|&c| !row[c].is_empty()).map(|c| {
            let d = crate::config::parse_date(&row[c]).expect("a date YYYY-MM-DD");
            crate::status::darktable_time(d) + 12 * 3_600_000_000 // at noon
        });
        let list: Vec<&str> = row[tags].split(", ").filter(|t| !t.is_empty()).collect();
        if list.is_empty() {
            w.library_rows.push((dir.clone(), id, when, None));
        }
        for t in list {
            // as the library query gives them: other tags as no photoflow tag
            let tag = t.starts_with("photoflow|").then(|| t.to_string());
            w.library_rows.push((dir.clone(), id, when, tag));
        }
    }
}

#[given(expr = "my configuration leaves out photos taken before {word}")]
fn cutoff_configured(w: &mut ScenarioWorld, date: String) {
    w.cutoff = Some(crate::config::parse_date(&date).expect("a date"));
}

#[when(expr = "I run {string}")]
fn run_status(w: &mut ScenarioWorld, cmd: String) {
    let all = match cmd.as_str() {
        "photoflow status" => false,
        "photoflow status --all" => true,
        other => panic!("unknown command {other}"),
    };
    let cutoff = w.cutoff.map(crate::status::darktable_time);
    let list = crate::status::summarize(w.library_rows.clone(), cutoff);
    w.status = Some(crate::status::format(&list, Path::new(STATUS_ROOT), all));
}

#[then("it prints:")]
fn it_prints(w: &mut ScenarioWorld, step: &gherkin::Step) {
    let want = step.docstring.as_ref().expect("a docstring");
    let want = want.strip_prefix('\n').unwrap_or(want);
    assert_eq!(
        w.status.as_deref().map(str::trim_end),
        Some(want.trim_end())
    );
}

#[when(expr = "I run {string} on the library of the running darktable")]
fn run_status_live(w: &mut ScenarioWorld, cmd: String) {
    assert_eq!(cmd, "photoflow status");
    let dir = w.with("darktable's configuration", |d| d.darktable_config());
    let list = crate::status::read(&dir, None).unwrap_or_else(|e| panic!("{e:#}"));
    w.status = Some(crate::status::format(&list, Path::new("/"), false));
}

#[then(expr = "it lists the first film roll with {string} and {string}")]
fn status_lists_roll(w: &mut ScenarioWorld, a: String, b: String) {
    let dir = roll_dir(w, "first");
    let shown = dir.trim_start_matches('/');
    let status = w.status.clone().expect("a status");
    let want = format!("  {shown}\n    {a}\n    {b}\n");
    assert!(status.contains(&want), "no {want:?} in:\n{status}");
}

#[given(expr = "photoflow's configuration leaves out photos taken before {word}")]
fn cutoff_in_darktable(w: &mut ScenarioWorld, date: String) {
    w.with("set the cut-off date", |d| d.cutoff(Some(&date)));
}

#[when(expr = "I look at the to-do panel and press {string}")]
fn look_and_press(w: &mut ScenarioWorld, button: String) {
    show_folder(w);
    w.with("press a button", |d| d.todo("press", &button));
    w.todo_summary = Some(w.with("read the panel", |d| d.todo("summary", "")));
}

#[then("it shows the folder as left out")]
fn panel_left_out(w: &mut ScenarioWorld) {
    assert_eq!(w.todo_summary.as_deref(), Some("left out"));
}

#[then(expr = "photoflow status lists the folder as left out")]
fn status_left_out(w: &mut ScenarioWorld) {
    let dir = w.with("darktable's configuration", |d| d.darktable_config());
    let list = crate::status::read(&dir, None).unwrap_or_else(|e| panic!("{e:#}"));
    let folder = w.folder[0].parent().unwrap().to_string_lossy().to_string();
    let f = list.iter().find(|f| f.path == folder).expect("the folder");
    assert_eq!(f.state(), crate::status::State::LeftOut, "{f:?}");
}

// US-17

/// The program photoflow setup is run with in the scenarios without darktable.
const SETUP_PROGRAM: &str = "/home/owner/.local/bin/photoflow";

fn setup_dir(w: &mut ScenarioWorld) -> PathBuf {
    w.setup_dir
        .get_or_insert_with(|| {
            static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let d = std::env::temp_dir()
                .join(format!("photoflow-setup-{}-{n}", std::process::id()))
                .join("darktable");
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            d
        })
        .clone()
}

fn luarc(w: &mut ScenarioWorld) -> String {
    std::fs::read_to_string(setup_dir(w).join("luarc")).unwrap_or_default()
}

#[given("a darktable configuration without photoflow's script")]
fn dt_config_without_photoflow(w: &mut ScenarioWorld) {
    let d = setup_dir(w);
    std::fs::write(d.join("darktablerc"), "write_sidecar_files=on import\n").unwrap();
}

#[given(expr = "a darktable configuration whose luarc loads my script {string}")]
fn dt_config_with_luarc(w: &mut ScenarioWorld, script: String) {
    let d = setup_dir(w);
    std::fs::write(d.join("luarc"), format!("require \"{script}\"")).unwrap();
}

#[given("a darktable configuration with an older photoflow script")]
fn dt_config_with_old_script(w: &mut ScenarioWorld) {
    let d = setup_dir(w);
    std::fs::create_dir_all(d.join("lua")).unwrap();
    std::fs::write(
        d.join("lua/photoflow.lua"),
        "-- an older photoflow script\n",
    )
    .unwrap();
    std::fs::write(d.join("luarc"), "require \"photoflow\"\n").unwrap();
}

fn run_setup(w: &mut ScenarioWorld) {
    let d = setup_dir(w);
    crate::setup::install(&d, Path::new(SETUP_PROGRAM)).unwrap_or_else(|e| panic!("{e:#}"));
}

#[when("I run photoflow setup")]
fn setup_once(w: &mut ScenarioWorld) {
    run_setup(w);
}

#[when("I run photoflow setup twice")]
fn setup_twice(w: &mut ScenarioWorld) {
    run_setup(w);
    run_setup(w);
}

fn photoflow_requires(rc: &str) -> usize {
    rc.lines()
        .filter(|l| l.trim() == "require \"photoflow\"")
        .count()
}

#[then("darktable loads photoflow's script")]
fn loads_script(w: &mut ScenarioWorld) {
    let rc = luarc(w);
    assert_eq!(photoflow_requires(&rc), 1, "luarc:\n{rc}");
    assert!(setup_dir(w).join("lua/photoflow.lua").is_file());
}

#[then(expr = "the luarc still loads {string}")]
fn luarc_keeps(w: &mut ScenarioWorld, script: String) {
    let rc = luarc(w);
    assert!(
        rc.lines()
            .any(|l| l.trim() == format!("require \"{script}\"")),
        "luarc:\n{rc}"
    );
}

#[then("it loads photoflow's script once")]
fn luarc_once(w: &mut ScenarioWorld) {
    let rc = luarc(w);
    assert_eq!(photoflow_requires(&rc), 1, "luarc:\n{rc}");
}

#[then("the script runs the program photoflow setup was run with")]
fn script_runs_program(w: &mut ScenarioWorld) {
    if w.setup_dir.is_some() {
        let script = std::fs::read_to_string(setup_dir(w).join("lua/photoflow.lua")).unwrap();
        let line = format!("local INSTALLED = \"{SETUP_PROGRAM}\"");
        assert!(script.contains(&line), "no {line:?} in the script");
    } else {
        let program = w.with("the script's program", |d| d.installed("program"));
        let exe = std::env::current_exe().unwrap();
        assert_eq!(Path::new(&program), exe);
    }
}

#[then("photoflow's styles lie next to the script")]
fn styles_next_to_script(w: &mut ScenarioWorld) {
    let dir = setup_dir(w).join(crate::setup::STYLES_DIR);
    for (name, text) in crate::setup::STYLES {
        let file = dir.join(format!("{name}.dtstyle"));
        assert_eq!(
            std::fs::read_to_string(&file).ok().as_deref(),
            Some(*text),
            "{}",
            file.display()
        );
    }
}

const MY_CSS: &str = "/* mine */\nlabel { font-weight: bold; }\n";

fn user_css(w: &mut ScenarioWorld) -> String {
    std::fs::read_to_string(setup_dir(w).join("user.css")).unwrap_or_default()
}

#[given("a darktable configuration whose user.css has my own rule")]
fn dt_config_with_css(w: &mut ScenarioWorld) {
    let d = setup_dir(w);
    std::fs::write(d.join("user.css"), MY_CSS).unwrap();
    std::fs::write(d.join("darktablerc-common"), "themes/usercss=FALSE\n").unwrap();
}

#[then("user.css still has my rule")]
fn css_keeps_mine(w: &mut ScenarioWorld) {
    let css = user_css(w);
    assert!(css.starts_with(MY_CSS), "user.css:\n{css}");
}

#[then(expr = "it colours photoflow's warning {string} once")]
fn css_colours_warning(w: &mut ScenarioWorld, colour: String) {
    let css = user_css(w);
    let rule = format!("#photoflow-warning {{ color: {colour}; }}");
    assert_eq!(css.matches(&rule).count(), 1, "user.css:\n{css}");
    assert_eq!(
        css.matches("#photoflow-warning").count(),
        1,
        "user.css:\n{css}"
    );
}

#[then("darktable's preference to read user.css is on")]
fn usercss_on(w: &mut ScenarioWorld) {
    let rc = std::fs::read_to_string(setup_dir(w).join("darktablerc-common")).unwrap();
    let lines: Vec<&str> = rc
        .lines()
        .filter(|l| l.starts_with("themes/usercss="))
        .collect();
    assert_eq!(lines, ["themes/usercss=TRUE"], "darktablerc-common:\n{rc}");
}

#[then("the script is the one built into the program")]
fn script_is_current(w: &mut ScenarioWorld) {
    let script = std::fs::read_to_string(setup_dir(w).join("lua/photoflow.lua")).unwrap();
    assert_eq!(script, crate::setup::script(Path::new(SETUP_PROGRAM)));
}

#[given("darktable was started after photoflow setup, without photoflow's styles")]
fn started_after_setup(w: &mut ScenarioWorld) {
    // the test darktable is always prepared that way (scenarios/app.rs); check the import ran
    let imported = w.with("the styles imported", |d| d.installed("imported"));
    for (name, _) in crate::setup::STYLES {
        assert!(
            imported.split('\u{1f}').any(|s| s == *name),
            "{name} not imported: {imported:?}"
        );
    }
}

#[then(expr = "darktable has the style {string}")]
fn has_style(w: &mut ScenarioWorld, name: String) {
    let styles = w.with("darktable's styles", |d| d.installed("styles"));
    assert!(styles.split('\u{1f}').any(|s| s == name), "no style {name}");
}

#[then("darktable still has all the styles it had before")]
fn styles_kept(w: &mut ScenarioWorld) {
    let before = w.with("darktable's styles before", |d| d.installed("before"));
    let styles = w.with("darktable's styles", |d| d.installed("styles"));
    let now: std::collections::BTreeSet<&str> = styles.split('\u{1f}').collect();
    assert!(
        before.split('\u{1f}').count() > 1,
        "no styles before: {before:?}"
    );
    for name in before.split('\u{1f}').filter(|n| !n.is_empty()) {
        assert!(now.contains(name), "the style {name} is gone");
    }
}

// lens correction in every edit (US-3)

fn lens_step(h: &crate::sidecar::History) -> Option<&crate::sidecar::Step> {
    h.steps.iter().find(|s| s.operation == "lens")
}

#[then("its edit corrects the lens as darktable does when I switch the correction on")]
fn edit_has_darktable_lens(w: &mut ScenarioWorld) {
    let ours = edit(w);
    let text = w.with("darktable's lens correction", |d| d.darktable_lens());
    let theirs = crate::sidecar::parse(&text).expect("the sidecar");
    let theirs = lens_step(&theirs).expect("darktable's lens correction");
    let ours = lens_step(&ours).unwrap_or_else(|| {
        let ops: Vec<_> = ours.steps.iter().map(|s| s.operation.as_str()).collect();
        panic!("no lens correction in the edit: {ops:?}")
    });
    assert_eq!(ours.modversion, theirs.modversion);
    // the method, corrections, mode, geometry and fine-tuning; the camera, lens, focal length,
    // aperture, distance and scale aren't used with the camera's correction data
    let used = |p: &[u8]| [p[0..12].to_vec(), p[32..36].to_vec(), p[292..].to_vec()].concat();
    assert_eq!(used(&ours.params), used(&theirs.params));
}

#[then(expr = "its edit corrects the lens with my preset {string}")]
fn edit_has_lens_preset(w: &mut ScenarioWorld, name: String) {
    let ours = edit(w);
    let ours = lens_step(&ours).unwrap_or_else(|| {
        let ops: Vec<_> = ours.steps.iter().map(|s| s.operation.as_str()).collect();
        panic!("no lens correction in the edit: {ops:?}")
    });
    let dir = w.with("darktable's configuration", |d| d.darktable_config());
    let preset = crate::lens::preset(&dir, &name).unwrap_or_else(|e| panic!("{e:#}"));
    assert_eq!(
        ours.params,
        crate::sidecar::decode(preset.get("params")).unwrap()
    );
}

// ---------------------------------------------------------------------------------------------
// US-16 — Optional export step
// ---------------------------------------------------------------------------------------------

/// A sidecar whose history has `modules`: "sharpen", "highpass", "neither" or
/// "<module>, switched off".
fn sidecar_with(modules: &str) -> String {
    let (op, on) = match modules.split_once(", ") {
        Some((op, "switched off")) => (op, false),
        Some(_) => panic!("unknown modules {modules:?}"),
        None if modules == "neither" => ("exposure", true),
        None => (modules, true),
    };
    format!(
        r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:darktable="http://darktable.sf.net/" darktable:history_end="1"><darktable:history><rdf:Seq><rdf:li darktable:num="0" darktable:operation="{op}" darktable:enabled="{}" darktable:modversion="1" darktable:params="00" darktable:multi_name="" darktable:multi_priority="0" darktable:blendop_version="14" darktable:blendop_params="00"/></rdf:Seq></darktable:history></rdf:Description></rdf:RDF></x:xmpmeta>"#,
        u8::from(on)
    )
}

#[given(regex = r"^a photo whose edit has (.+) switched on$")]
fn edit_with_modules(w: &mut ScenarioWorld, modules: String) {
    w.export_edit = Some(crate::sidecar::parse(&sidecar_with(&modules)).expect("the sidecar"));
}

#[when("the export preset is chosen for it")]
fn choose_export_preset(w: &mut ScenarioWorld) {
    w.export_preset = Some(crate::export::preset(
        w.export_edit.as_ref().expect("an edit"),
    ));
}

#[then(expr = "it is {string}")]
fn export_preset_is(w: &mut ScenarioWorld, preset: String) {
    assert_eq!(w.export_preset, Some(preset.as_str()));
}

/// The style each preset brings, by what the export module shows: only "Fotobuch (neu)" has the
/// print style (US-5).
fn has_print_style(preset: &str, style: &str) -> bool {
    (style == "photoflow Druck v1") == (preset == crate::export::NEW_PRESET)
}

/// Gives the photos an edit that sharpens: the print style, which has sharpen "mehr schärfen".
fn sharpen_edits(w: &mut ScenarioWorld, photos: &[PathBuf]) {
    for p in photos {
        w.with("use the photo", |d| d.use_photo(p));
        w.with("apply a style with sharpening", |d| {
            d.apply_style_in_lighttable()
        });
    }
}

fn warnings(w: &mut ScenarioWorld) -> (u32, String) {
    let text = w.with("read the warnings", |d| d.export("warnings", ""));
    let (n, msg) = text.split_once('\t').unwrap_or((&text, ""));
    (n.parse().expect("a count"), msg.to_string())
}

fn press_export(w: &mut ScenarioWorld, button: &str) {
    let photos = w.folder.clone();
    w.with("select", |d| d.select(&photos));
    w.warnings_before = warnings(w).0;
    w.with("press the button", |d| d.export("button", button));
}

#[given("a folder with one photo whose edit sharpens and one whose edit doesn't")]
fn folder_old_and_new(w: &mut ScenarioWorld) {
    w.folder = w.with("import a folder without the tool", |d| d.old_folder(2));
    let first = w.folder[..1].to_vec();
    sharpen_edits(w, &first);
}

#[given("two photos whose edits sharpen")]
fn two_sharpened(w: &mut ScenarioWorld) {
    w.folder = w.with("import a folder without the tool", |d| d.old_folder(2));
    let photos = w.folder.clone();
    sharpen_edits(w, &photos);
}

#[given("a photo whose edit sharpens")]
fn one_sharpened(w: &mut ScenarioWorld) {
    w.folder = w.with("import a folder without the tool", |d| d.old_folder(1));
    let photos = w.folder.clone();
    sharpen_edits(w, &photos);
}

#[when(expr = "I select both and press {string}")]
fn select_both_and_press(w: &mut ScenarioWorld, button: String) {
    press_export(w, &button);
}

#[when(expr = "I press {string}")]
fn press_for_print(w: &mut ScenarioWorld, button: String) {
    press_export(w, &button);
}

#[then(expr = "the first is exported with {string} and the second with {string}")]
fn exported_with(w: &mut ScenarioWorld, first: String, second: String) {
    let text = w.with("read the last export", |d| d.export("last", ""));
    for (photo, preset) in w.folder.iter().zip([first, second]) {
        let raw = photo.to_string_lossy();
        let line = text
            .lines()
            .find(|l| l.split('\t').next() == Some(&raw))
            .unwrap_or_else(|| panic!("{raw} wasn't exported: {text:?}"));
        let f: Vec<&str> = line.split('\t').collect();
        assert_eq!(f[1], preset, "{raw}");
        assert!(
            has_print_style(&preset, f[2]),
            "{raw} exported with style {:?}",
            f[2]
        );
        assert!(Path::new(f[3]).is_file(), "no exported file {}", f[3]);
    }
}

#[then(expr = "the export module shows {string}")]
fn export_module_shows(w: &mut ScenarioWorld, preset: String) {
    let style = w.with("read the export style", |d| d.export("style", ""));
    assert!(
        has_print_style(&preset, &style),
        "the export module's style is {style:?}"
    );
}

#[when(expr = "I export them with {string}")]
fn export_manually(w: &mut ScenarioWorld, preset: String) {
    let photos = w.folder.clone();
    w.with("select", |d| d.select(&photos));
    w.warnings_before = warnings(w).0;
    w.with("export with darktable", |d| d.export("manual", &preset));
}

#[then("darktable shows one message naming both photos")]
fn one_message_both(w: &mut ScenarioWorld) {
    let (n, msg) = warnings(w);
    assert_eq!(n, w.warnings_before + 1, "warnings shown: {msg:?}");
    for p in &w.folder {
        let stem = p.file_stem().unwrap().to_string_lossy();
        assert!(msg.contains(&*stem), "{stem} not in {msg:?}");
    }
}

#[then("darktable shows no warning")]
fn no_warning(w: &mut ScenarioWorld) {
    let (n, msg) = warnings(w);
    assert_eq!(n, w.warnings_before, "a warning was shown: {msg:?}");
}
