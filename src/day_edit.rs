//! The day edit (US-9): the photo's import history plus the day look, with an exposure found by
//! rendering (ADR-0004).
//!
//! The tool never rewrites what darktable applied on import: it appends entries to the photo's
//! history, as darktable does for every change. Appended are: a disabled copy of the import's
//! display transform and of earlier tool steps that are no longer wanted, the exposure, the look
//! (AgX "punchy", or sigmoid "ACES 100-nit like" with color balance rgb "vibrant colors"), local
//! contrast "clarity" and, when switched on, diffuse or sharpen "dehaze". The tool's own steps are
//! recognised by their instance names, which start with "photoflow".

use crate::aurora::Image;
use crate::history_edit::{Entry, active, parse, with_instances, write};
use crate::sidecar;
use anyhow::{Context, Result, bail};

/// The modules the day edit adds, as darktable's built-in presets (darktable 5.6.1).
pub const MODULES_XMP: &str = include_str!("../data/day-modules.xmp");
/// A history with nothing in it: darktable's defaults only (the self-test's base, US-9).
pub const EMPTY_HISTORY: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description xmlns:darktable="http://darktable.sf.net/" darktable:history_end="0"/>
</rdf:RDF></x:xmpmeta>"#;
/// Longest edge of the renders the exposure is solved on; the targets depend on it (US-6).
pub const RENDER_SIZE: u32 = 500;
/// AgX: the brightest 10 % at this luminance (US-6).
pub const AGX_P90: f64 = 0.675;
/// sigmoid: the brightest 1 % at this luminance (US-6).
pub const SIGMOID_P99: f64 = 0.885;
/// Share of bright, colourless pixels in the bottom half of the frame above which a photo counts
/// as a snow scene; only the bottom half, since white or grey clouds look the same (2026-11-29:
/// _DSC8132, overcast, 0.45 of the whole frame, 0.008 of the bottom half). "Bright" is relative to
/// the image (above 60 % of its 90th percentile): the exposure rule fixes the brightest 10 %, so
/// an absolute threshold can't see snow (2026-11-29, bottom half: _DSC6299 0.37, _DSC6560 0.04).
pub const SNOW_SHARE: f64 = 0.14;
/// The aurora check edit with highlight reconstruction off ("clip"): clipped raw highlights stay a
/// flat plateau at the image's maximum (journal 2026-11-26).
pub const CLIP_CHECK_XMP: &str = include_str!("../data/clip-check.xmp");
/// Share of the frame clipped above which the exposure is to be checked: 16 of 882 day photos,
/// all backlit scenes with blown sky next to the sun.
pub const CLIP_SHARE: f64 = 0.003;

/// Share of pixels within 0.5 % of the image's maximum, in a clip-check render.
pub fn clipped_share(img: &Image) -> f64 {
    let n = img.width * img.height;
    let max = |i: usize| {
        img.rgb[3 * i]
            .max(img.rgb[3 * i + 1])
            .max(img.rgb[3 * i + 2])
    };
    let top = (0..n).map(max).fold(f32::MIN, f32::max);
    (0..n).filter(|&i| max(i) >= 0.995 * top).count() as f64 / n as f64
}

/// Tag prefixes of the owner's switches (ADR-0002).
pub const LOOK_TAG: &str = "photoflow|look|";
pub const DEHAZE_TAG: &str = "photoflow|dehaze|";
const OWN: &str = "photoflow";
/// Switched off when darktable applied them on import: display transforms (the look replaces
/// them) and sharpening (print sharpening comes with the export, US-5).
const DISPLAY: [&str; 6] = [
    "filmicrgb",
    "sigmoid",
    "agx",
    "basecurve",
    "filmic",
    "sharpen",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Agx,
    Sigmoid,
}

/// What the owner's tags ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Switches {
    /// `None`: no look tag, the tool's default.
    pub look: Option<Look>,
    /// Both look tags are set.
    pub look_conflict: bool,
    pub dehaze: bool,
}

pub fn switches(tags: &[String]) -> Switches {
    let has = |t: &str| tags.iter().any(|x| x == t);
    let agx = has(&format!("{LOOK_TAG}agx"));
    let sigmoid = has(&format!("{LOOK_TAG}sigmoid"));
    Switches {
        look: match (agx, sigmoid) {
            (true, false) => Some(Look::Agx),
            (false, true) => Some(Look::Sigmoid),
            _ => None,
        },
        look_conflict: agx && sigmoid,
        // "off" wins over "on": the safe side
        dehaze: has(&format!("{DEHAZE_TAG}on")) && !has(&format!("{DEHAZE_TAG}off")),
    }
}

/// The edit the switches ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wanted {
    pub look: Look,
    pub dehaze: bool,
}

impl From<Switches> for Wanted {
    fn from(s: Switches) -> Self {
        Wanted {
            look: s.look.unwrap_or(Look::Agx),
            dehaze: s.dehaze,
        }
    }
}

/// The day edit a history carries, if any: from the tool's active steps.
pub fn current(history: &sidecar::History) -> Option<Wanted> {
    let own = |op: &str| {
        history
            .steps
            .iter()
            .any(|s| s.operation == op && s.multi_name.starts_with(OWN))
    };
    let look = match (own("agx"), own("sigmoid")) {
        (true, false) => Look::Agx,
        (false, true) => Look::Sigmoid,
        _ => return None,
    };
    Some(Wanted {
        look,
        dehaze: own("diffuse"),
    })
}

/// The template entry for `op` from [`MODULES_XMP`].
fn template(op: &str) -> Result<Entry> {
    parse(MODULES_XMP)?
        .entries
        .into_iter()
        .find(|e| e.get("operation") == op)
        .with_context(|| format!("no {op} in the day modules"))
}

fn template_order() -> Result<String> {
    parse(MODULES_XMP)?
        .order_list
        .context("no order list in the day modules")
}

/// The white balance's modes "camera reference" and "as shot to reference" (darktable 5.6.1,
/// version 4 of its parameters): both leave the white balance to a color calibration.
const WB_TO_REFERENCE: [i32; 2] = [3, 4];

/// Whether the day edit adds its color calibration "as shot in camera": when the white balance
/// is left to one (darktable's default, also when the history has no white balance step) and the
/// import has none of its own. Without it the photo keeps a yellow-green cast.
fn needs_white_balance(was_active: &[Entry]) -> Result<bool> {
    let mut steps = Vec::new();
    for e in was_active {
        steps.push(ActiveStep {
            operation: e.get("operation"),
            prio: e.prio(),
            name: e.get("multi_name"),
            modversion: e.get("modversion").parse().unwrap_or(0),
            params: sidecar::decode(e.get("params"))?,
        });
    }
    Ok(white_balance_left_open(&steps))
}

/// A day edit made before the tool added its color calibration, on a photo that needs it: the
/// edit is redone.
pub fn lacks_white_balance(history: &sidecar::History) -> bool {
    let steps: Vec<ActiveStep> = history
        .steps
        .iter()
        .map(|s| ActiveStep {
            operation: &s.operation,
            prio: s.multi_priority,
            name: &s.multi_name,
            modversion: s.modversion,
            params: s.params.clone(),
        })
        .collect();
    white_balance_left_open(&steps)
        && !steps
            .iter()
            .any(|s| s.operation == "channelmixerrgb" && s.name.starts_with(OWN))
}

struct ActiveStep<'a> {
    operation: &'a str,
    prio: u32,
    name: &'a str,
    modversion: u32,
    params: Vec<u8>,
}

fn white_balance_left_open(steps: &[ActiveStep]) -> bool {
    let import = |s: &&ActiveStep| !s.name.starts_with(OWN);
    if steps
        .iter()
        .filter(import)
        .any(|s| s.operation == "channelmixerrgb")
    {
        return false;
    }
    match steps
        .iter()
        .filter(import)
        .find(|s| s.operation == "temperature" && s.prio == 0)
    {
        None => true,
        Some(wb) => match (wb.modversion, wb.params.get(16..20)) {
            (4, Some(mode)) => {
                WB_TO_REFERENCE.contains(&i32::from_le_bytes(mode.try_into().unwrap()))
            }
            _ => false,
        },
    }
}

/// The photo's history with the day edit appended; `ev` is the exposure in EV.
pub fn build(sidecar_text: &str, wanted: Wanted, ev: f64) -> Result<String> {
    let p = parse(sidecar_text)?;
    let mut entries = p.entries.clone();
    let was_active: Vec<Entry> = active(&p.entries).into_iter().cloned().collect();
    let own = |e: &Entry| e.get("multi_name").starts_with(OWN);

    let mut add: Vec<Entry> = Vec::new();
    let mut steps: Vec<&str> = match wanted.look {
        Look::Agx => vec!["agx"],
        Look::Sigmoid => vec!["sigmoid", "colorbalancergb"],
    };
    if needs_white_balance(&was_active)? {
        steps.push("channelmixerrgb");
    }
    steps.push("bilat");
    if wanted.dehaze {
        steps.push("diffuse");
    }
    // switch off: the import's display transform and the tool's steps no longer wanted
    for e in &was_active {
        let op = e.get("operation");
        let unwanted_own = own(e) && !steps.contains(&op);
        let import_display = !own(e) && DISPLAY.contains(&op);
        if unwanted_own || import_display {
            let mut off = (*e).clone();
            off.set("enabled", "0".into());
            add.push(off);
        }
    }
    // the exposure: the import's main instance, or the template's
    let mut exposure = was_active
        .iter()
        .find(|e| e.get("operation") == "exposure" && e.prio() == 0 && !own(e))
        .cloned()
        .unwrap_or(template("exposure")?);
    let mut params = sidecar::decode(exposure.get("params"))?;
    if params.len() < 12 {
        bail!("unexpected exposure parameters");
    }
    params[8..12].copy_from_slice(&(ev as f32).to_le_bytes());
    exposure.set("params", sidecar::encode(&params));
    exposure.set("enabled", "1".into());
    add.push(exposure);
    // the look: the tool's instance where there is one, else a free one
    let mut new_instances = Vec::new();
    for op in steps {
        let mut e = template(op)?;
        let prio = match entries.iter().find(|x| x.get("operation") == op && own(x)) {
            Some(x) => x.prio(),
            None => match entries
                .iter()
                .filter(|x| x.get("operation") == op)
                .map(Entry::prio)
                .max()
            {
                Some(m) => m + 1,
                None => 0,
            },
        };
        e.set("multi_priority", prio.to_string());
        if prio > 0 {
            new_instances.push((op.to_string(), prio));
        }
        add.push(e);
    }
    for (i, mut e) in add.into_iter().enumerate() {
        e.set("num", (p.entries.len() + i).to_string());
        entries.push(e);
    }

    // an extra instance needs an explicit order list (journal 2026-11-23)
    let (version, list) = match (&p.order_list, new_instances.is_empty()) {
        (Some(l), _) => (
            p.order_version.clone(),
            Some(with_instances(l, &new_instances)?),
        ),
        (None, true) => (p.order_version.clone(), None),
        (None, false) if p.order_version == "4" || p.order_version.is_empty() => (
            "4".to_string(),
            Some(with_instances(&template_order()?, &new_instances)?),
        ),
        (None, false) => bail!("can't add a second module instance to this history"),
    };
    let mut attrs = vec![
        ("xmp_version", "5".to_string()),
        ("auto_presets_applied", "1".to_string()),
        ("history_end", entries.len().to_string()),
    ];
    if !version.is_empty() {
        attrs.push(("iop_order_version", version));
    }
    if let Some(l) = list {
        attrs.push(("iop_order_list", l));
    }
    Ok(write(&attrs, &entries, &p.masks))
}

/// Luminance statistics of a render: the given upper percentile and the snow share.
pub struct Stats {
    pub percentile: f64,
    pub snow: f64,
}

pub fn stats(img: &Image, percentile: f64) -> Stats {
    let n = img.width * img.height;
    let mut lum = Vec::with_capacity(n);
    let mut chroma = Vec::with_capacity(n);
    for i in 0..n {
        let (r, g, b) = (
            f64::from(img.rgb[3 * i]),
            f64::from(img.rgb[3 * i + 1]),
            f64::from(img.rgb[3 * i + 2]),
        );
        lum.push(0.2126 * r + 0.7152 * g + 0.0722 * b);
        chroma.push(r.max(g).max(b) - r.min(g).min(b));
    }
    let mut sorted = lum.clone();
    sorted.sort_by(f64::total_cmp);
    let at = |q: f64| sorted[((q * n as f64) as usize).min(n - 1)];
    let bright = 0.6 * at(0.90);
    // the bottom half only: white or grey clouds above aren't snow
    let from = (img.height / 2) * img.width;
    let snow = lum[from..]
        .iter()
        .zip(&chroma[from..])
        .filter(|(l, c)| **l > bright && **c < 0.06)
        .count();
    Stats {
        percentile: at(percentile),
        snow: snow as f64 / (n - from).max(1) as f64,
    }
}

/// Result of solving the exposure.
pub struct Solved {
    pub xmp: String,
    pub ev: f64,
    /// The target was met (within 0.1 in log2 of the statistic).
    pub reached: bool,
    pub snow: bool,
}

/// Solves the exposure for `wanted`, rendering with `render` (an edit's XMP text → image).
pub fn solve(
    sidecar_text: &str,
    wanted: Wanted,
    mut render: impl FnMut(&str) -> Result<Image>,
) -> Result<Solved> {
    let (pct, target, slope0, start) = match wanted.look {
        Look::Agx => (0.90, AGX_P90, 0.6, 1.0),
        Look::Sigmoid => (0.99, SIGMOID_P99, 0.3, 1.0),
    };
    let t = target.log2();
    let mut ev = start;
    let mut pts: Vec<(f64, f64)> = Vec::new();
    let mut last = None;
    for _ in 0..6 {
        let xmp = build(sidecar_text, wanted, ev)?;
        let s = stats(&render(&xmp)?, pct);
        let y = s.percentile.max(1e-4).log2();
        pts.push((ev, y));
        last = Some((xmp, ev, y, s.snow));
        if (y - t).abs() < 0.04 {
            break;
        }
        let slope = match pts.len() {
            n if n > 1 && pts[n - 1].0 != pts[n - 2].0 => {
                ((pts[n - 1].1 - pts[n - 2].1) / (pts[n - 1].0 - pts[n - 2].0)).clamp(0.1, 2.0)
            }
            _ => slope0,
        };
        ev += ((t - y) / slope).clamp(-3.0, 3.0);
    }
    let (xmp, ev, y, snow) = last.context("no render")?;
    Ok(Solved {
        xmp,
        ev,
        reached: (y - t).abs() <= 0.1,
        snow: snow > SNOW_SHARE,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(t: &[&str]) -> Vec<String> {
        t.iter().map(|s| s.to_string()).collect()
    }

    fn import(extra: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description xmlns:darktable="http://darktable.sf.net/" darktable:history_end="3" darktable:iop_order_version="4">
<darktable:history><rdf:Seq>
<rdf:li darktable:num="0" darktable:operation="lens" darktable:enabled="1" darktable:modversion="10" darktable:params="00" darktable:multi_name="" darktable:multi_priority="0" darktable:blendop_version="14" darktable:blendop_params="00"/>
<rdf:li darktable:num="1" darktable:operation="exposure" darktable:enabled="1" darktable:modversion="7" darktable:params="00000000000000000000003f0000000000000000" darktable:multi_name="" darktable:multi_priority="0" darktable:blendop_version="14" darktable:blendop_params="00"/>
<rdf:li darktable:num="2" darktable:operation="sigmoid" darktable:enabled="1" darktable:modversion="3" darktable:params="00" darktable:multi_name="" darktable:multi_priority="0" darktable:blendop_version="14" darktable:blendop_params="00"/>
{extra}</rdf:Seq></darktable:history>
</rdf:Description></rdf:RDF></x:xmpmeta>"#
        )
    }

    fn ops(xmp: &str) -> Vec<(String, u32, String)> {
        sidecar::parse(xmp)
            .unwrap()
            .steps
            .iter()
            .map(|s| (s.operation.clone(), s.multi_priority, s.multi_name.clone()))
            .collect()
    }

    #[test]
    fn a_flat_plateau_at_the_maximum_counts_as_clipped() {
        let mut rgb = vec![0.3f32; 100 * 100 * 3];
        for v in rgb.iter_mut().take(3 * 100) {
            *v = 0.9; // one row of 100: 1 % at the maximum
        }
        let img = Image {
            width: 100,
            height: 100,
            rgb,
        };
        assert!((clipped_share(&img) - 0.01).abs() < 1e-9);
    }

    #[test]
    fn switches_from_tags() {
        let s = switches(&tags(&[]));
        assert_eq!((s.look, s.look_conflict, s.dehaze), (None, false, false));
        assert_eq!(
            switches(&tags(&["photoflow|look|sigmoid"])).look,
            Some(Look::Sigmoid)
        );
        assert!(switches(&tags(&["photoflow|look|sigmoid", "photoflow|look|agx"])).look_conflict);
        assert!(switches(&tags(&["photoflow|dehaze|on"])).dehaze);
        assert!(!switches(&tags(&["photoflow|dehaze|on", "photoflow|dehaze|off"])).dehaze);
    }

    #[test]
    fn the_import_stays_and_the_look_replaces_its_display_transform() {
        let agx = Wanted {
            look: Look::Agx,
            dehaze: false,
        };
        let x = build(&import(""), agx, 1.5).unwrap();
        let active = ops(&x);
        assert!(active.iter().any(|(o, _, _)| o == "lens"));
        assert!(
            !active
                .iter()
                .any(|(o, _, n)| o == "sigmoid" && n.is_empty())
        );
        assert!(
            active
                .iter()
                .any(|(o, _, n)| o == "agx" && n.starts_with("photoflow"))
        );
        assert!(
            active
                .iter()
                .any(|(o, _, n)| o == "bilat" && n.starts_with("photoflow"))
        );
        assert!(!active.iter().any(|(o, _, _)| o == "sharpen"));
        // the import's own entries are untouched and come first
        let h = parse(&x).unwrap();
        assert_eq!(h.entries[..3], parse(&import("")).unwrap().entries[..]);
        assert_eq!(current(&sidecar::parse(&x).unwrap()), Some(agx));
        // the exposure is set
        let e = sidecar::parse(&x).unwrap();
        let exp = e.steps.iter().find(|s| s.operation == "exposure").unwrap();
        assert_eq!(
            f32::from_le_bytes(exp.params[8..12].try_into().unwrap()),
            1.5
        );
    }

    #[test]
    fn switching_replaces_the_tools_steps() {
        let first = build(
            &import(""),
            Wanted {
                look: Look::Agx,
                dehaze: true,
            },
            1.0,
        )
        .unwrap();
        let second = build(
            &first,
            Wanted {
                look: Look::Sigmoid,
                dehaze: false,
            },
            0.8,
        )
        .unwrap();
        let active = ops(&second);
        assert!(!active.iter().any(|(o, _, _)| o == "agx"));
        assert!(!active.iter().any(|(o, _, _)| o == "diffuse"));
        assert!(
            active
                .iter()
                .any(|(o, _, n)| o == "sigmoid" && n.starts_with("photoflow"))
        );
        assert!(
            active
                .iter()
                .any(|(o, _, n)| o == "colorbalancergb" && n.starts_with("photoflow"))
        );
        assert_eq!(
            current(&sidecar::parse(&second).unwrap()),
            Some(Wanted {
                look: Look::Sigmoid,
                dehaze: false
            })
        );
        // the same edit twice: the same active steps
        let again = build(
            &second,
            Wanted {
                look: Look::Sigmoid,
                dehaze: false,
            },
            0.8,
        )
        .unwrap();
        assert_eq!(
            sidecar::parse(&again).unwrap().fingerprint(),
            sidecar::parse(&second).unwrap().fingerprint()
        );
    }

    #[test]
    fn an_existing_instance_gets_a_second_one_with_an_order_list() {
        let own_bilat = r#"<rdf:li darktable:num="3" darktable:operation="bilat" darktable:enabled="1" darktable:modversion="3" darktable:params="00" darktable:multi_name="" darktable:multi_priority="0" darktable:blendop_version="14" darktable:blendop_params="00"/>
"#;
        let x = import(own_bilat).replace("history_end=\"3\"", "history_end=\"4\"");
        let e = build(
            &x,
            Wanted {
                look: Look::Agx,
                dehaze: false,
            },
            1.0,
        )
        .unwrap();
        assert!(ops(&e).contains(&("bilat".into(), 0, "".into())));
        assert!(ops(&e).contains(&("bilat".into(), 1, "photoflow clarity".into())));
        assert!(e.contains("bilat,0,bilat,1"));
    }

    /// The import's white balance (darktable 5.6.1, version 4) in this mode, camera coefficients.
    fn white_balance(mode: i32) -> String {
        let mut p = Vec::new();
        for v in [2.76f32, 1.0, 1.72, 0.0] {
            p.extend_from_slice(&v.to_le_bytes());
        }
        p.extend_from_slice(&mode.to_le_bytes());
        format!(
            r#"<rdf:li darktable:num="3" darktable:operation="temperature" darktable:enabled="1" darktable:modversion="4" darktable:params="{}" darktable:multi_name="" darktable:multi_priority="0" darktable:blendop_version="14" darktable:blendop_params="00"/>
"#,
            sidecar::encode(&p)
        )
    }

    fn day(x: &str) -> String {
        let wanted = Wanted {
            look: Look::Sigmoid,
            dehaze: false,
        };
        build(
            &x.replace("history_end=\"3\"", "history_end=\"4\""),
            wanted,
            1.0,
        )
        .unwrap()
    }

    fn calibrated(xmp: &str) -> bool {
        sidecar::parse(xmp).unwrap().steps.iter().any(|s| {
            s.operation == "channelmixerrgb"
                && s.multi_name.starts_with("photoflow")
                // illuminant "as shot in camera"
                && s.params[120..124] == 10i32.to_le_bytes()
        })
    }

    #[test]
    fn a_white_balance_left_to_a_color_calibration_gets_as_shot_in_camera() {
        // darktable's default (no step yet) and its modes "camera reference", "as shot to reference"
        for x in [
            import(""),
            import(&white_balance(3)),
            import(&white_balance(4)),
        ] {
            let e = day(&x);
            assert!(calibrated(&e));
            assert!(!lacks_white_balance(&sidecar::parse(&e).unwrap()));
        }
    }

    #[test]
    fn a_white_balance_set_in_its_own_module_gets_no_color_calibration() {
        // "as shot", "user defined"
        for mode in [0, 2] {
            let e = day(&import(&white_balance(mode)));
            assert!(!calibrated(&e));
            assert!(!lacks_white_balance(&sidecar::parse(&e).unwrap()));
        }
    }

    #[test]
    fn the_imports_color_calibration_stays_alone() {
        let cat = r#"<rdf:li darktable:num="3" darktable:operation="channelmixerrgb" darktable:enabled="1" darktable:modversion="3" darktable:params="00" darktable:multi_name="" darktable:multi_priority="0" darktable:blendop_version="14" darktable:blendop_params="00"/>
"#;
        let e = day(&import(cat));
        assert!(!calibrated(&e));
        assert_eq!(
            ops(&e)
                .iter()
                .filter(|(o, ..)| o == "channelmixerrgb")
                .count(),
            1
        );
    }

    #[test]
    fn an_earlier_day_edit_without_the_color_calibration_is_redone() {
        let e = day(&import(&white_balance(4)));
        // the same edit as the tool made it before: without the color calibration
        let earlier = e.replace(
            "darktable:operation=\"channelmixerrgb\" darktable:enabled=\"1\"",
            "darktable:operation=\"channelmixerrgb\" darktable:enabled=\"0\"",
        );
        assert_ne!(earlier, e);
        assert!(lacks_white_balance(&sidecar::parse(&earlier).unwrap()));
    }

    #[test]
    fn only_the_bottom_half_counts_as_snow() {
        // white above, dark green below: clouds over land
        let (w, h) = (4, 4);
        let mut rgb = Vec::new();
        for y in 0..h {
            for _ in 0..w {
                rgb.extend(if y < h / 2 {
                    [0.9, 0.9, 0.9]
                } else {
                    [0.1, 0.2, 0.1]
                });
            }
        }
        let clouds = Image {
            width: w,
            height: h,
            rgb,
        };
        assert_eq!(stats(&clouds, 0.9).snow, 0.0);
        // upside down: snow below a dark sky
        let mut rgb = clouds.rgb.clone();
        rgb.reverse();
        let snow = Image {
            width: w,
            height: h,
            rgb,
        };
        assert_eq!(stats(&snow, 0.9).snow, 1.0);
    }
}
