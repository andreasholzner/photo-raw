//! Sorting a photo into day, aurora or a question for the owner (US-7).

use crate::aurora::{self, Image};
use crate::darktable::Darktable;
use crate::exif::Exposure;
use crate::scene::{self, Scene};
use anyhow::Result;
use std::path::{Path, PathBuf};

/// Something only the owner can decide; it becomes an open step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Question {
    DayOrNight,
}

impl Question {
    /// The open step that lists the photo.
    pub fn open_step(self) -> &'static str {
        match self {
            Question::DayOrNight => "day or night?",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Day,
    /// A night photo without aurora (stars, moonlight, city lights).
    Night,
    Aurora,
    Ask(Question),
}

/// The owner's answer to "day or night?" (US-14): a tag on the photo, which always wins over the
/// exposure. Both answers at once answer nothing.
pub const ANSWER_TAG: &str = "photoflow|day or night|";

/// The scene the owner's tags give, if they give one.
pub fn answer(tags: &[String]) -> Option<Scene> {
    let day = tags.iter().any(|t| *t == format!("{ANSWER_TAG}day"));
    let night = tags.iter().any(|t| *t == format!("{ANSWER_TAG}night"));
    match (day, night) {
        (true, false) => Some(Scene::Day),
        (false, true) => Some(Scene::Night),
        _ => None,
    }
}

/// Classifies a photo by its exposure, or by the owner's answer; night photos are checked for
/// aurora on a check render, which is only made for them.
pub fn classify(
    exposure: &Exposure,
    answer: Option<Scene>,
    check_render: impl FnOnce() -> Result<Image>,
) -> Result<Class> {
    Ok(match answer.unwrap_or_else(|| scene::classify(exposure)) {
        Scene::Day => Class::Day,
        Scene::Unclear => Class::Ask(Question::DayOrNight),
        Scene::Night if aurora::has_aurora(&check_render()?) => Class::Aurora,
        Scene::Night => Class::Night,
    })
}

/// Makes the aurora check renders with darktable-cli.
pub struct AuroraCheck {
    dt: Darktable,
    xmp: PathBuf,
    out: PathBuf,
}

impl AuroraCheck {
    /// `work` holds the check edit and the renders.
    pub fn new(dt: Darktable, work: &Path) -> Result<Self> {
        std::fs::create_dir_all(work)?;
        let xmp = work.join("aurora-check.xmp");
        std::fs::write(&xmp, aurora::CHECK_XMP)?;
        Ok(Self {
            dt,
            xmp,
            out: work.to_path_buf(),
        })
    }

    pub fn render(&self, raw: &Path) -> Result<Image> {
        let name = raw.file_name().unwrap_or_default().to_string_lossy();
        let out = self.out.join(format!("{name}.pfm"));
        self.dt.render(raw, &self.xmp, &out, aurora::RENDER_SIZE)?;
        aurora::load_pfm(&out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exp(ev100: f64) -> Exposure {
        Exposure {
            time: 1.0,
            aperture: Some(2f64.powf(ev100 / 2.0)),
            iso: 100.0,
        }
    }

    fn flat() -> Result<Image> {
        Ok(Image {
            width: 300,
            height: 200,
            rgb: vec![0.1; 300 * 200 * 3],
        })
    }

    #[test]
    fn only_night_photos_are_rendered() {
        let never = || -> Result<Image> { panic!("rendered a photo that isn't night") };
        assert_eq!(classify(&exp(14.0), None, never).unwrap(), Class::Day);
        assert_eq!(
            classify(&exp(5.0), None, never).unwrap(),
            Class::Ask(Question::DayOrNight)
        );
        assert_eq!(classify(&exp(-2.0), None, flat).unwrap(), Class::Night);
    }

    #[test]
    fn the_owners_answer_wins() {
        let never = || -> Result<Image> { panic!("rendered a day photo") };
        assert_eq!(
            classify(&exp(5.0), Some(Scene::Day), never).unwrap(),
            Class::Day
        );
        assert_eq!(
            classify(&exp(5.0), Some(Scene::Night), flat).unwrap(),
            Class::Night
        );
        let t = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            answer(&t(&["photoflow|day or night|night"])),
            Some(Scene::Night)
        );
        let both = t(&["photoflow|day or night|night", "photoflow|day or night|day"]);
        assert_eq!(answer(&both), None);
    }
}
