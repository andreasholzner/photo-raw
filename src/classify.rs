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
    /// The scene brightness is between day and night, or the owner chose two classes (US-26).
    Class,
}

impl Question {
    /// The open step that lists the photo.
    pub fn open_step(self) -> &'static str {
        match self {
            Question::Class => "choose a photo classification",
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

/// The owner's class (US-26): a tag on the photo that always wins over the scene brightness and
/// the aurora check.
pub const CHOSEN_TAG: &str = "photoflow|chosen class|";
/// The owner's earlier answer to "day or night?" (US-14), from before US-26: still read.
pub const ANSWER_TAG: &str = "photoflow|day or night|";

/// What the owner's tags decide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// A class the owner chose: nothing is measured.
    Chosen(Class),
    /// An earlier answer "night": a night photo, checked for aurora.
    Night,
    /// More than one class: the owner is asked.
    Conflict,
}

/// The owner's answer from the photo's tags, if they give one; a chosen class wins over an
/// earlier "day or night" answer.
pub fn answer(tags: &[String]) -> Option<Answer> {
    let values = |prefix: &str| -> Vec<&str> {
        let mut v: Vec<&str> = tags.iter().filter_map(|t| t.strip_prefix(prefix)).collect();
        v.sort();
        v.dedup();
        v
    };
    let chosen = values(CHOSEN_TAG);
    let (prefix_values, earlier) = if chosen.is_empty() {
        (values(ANSWER_TAG), true)
    } else {
        (chosen, false)
    };
    match prefix_values.as_slice() {
        [] => None,
        ["day"] => Some(Answer::Chosen(Class::Day)),
        ["night"] if earlier => Some(Answer::Night),
        ["night"] => Some(Answer::Chosen(Class::Night)),
        ["aurora"] if !earlier => Some(Answer::Chosen(Class::Aurora)),
        _ => Some(Answer::Conflict),
    }
}

/// Whether classifying needs the aurora check render.
pub fn needs_check(exposure: &Exposure, answer: Option<Answer>) -> bool {
    match answer {
        Some(Answer::Night) => true,
        Some(_) => false,
        None => scene::classify(exposure) == Scene::Night,
    }
}

/// Classifies a photo by its exposure, or by the owner's answer; night photos are checked for
/// aurora on a check render, which is only made for them.
pub fn classify(
    exposure: &Exposure,
    answer: Option<Answer>,
    check_render: impl FnOnce() -> Result<Image>,
) -> Result<Class> {
    let scene = match answer {
        Some(Answer::Chosen(class)) => return Ok(class),
        Some(Answer::Conflict) => return Ok(Class::Ask(Question::Class)),
        Some(Answer::Night) => Scene::Night,
        None => scene::classify(exposure),
    };
    Ok(match scene {
        Scene::Day => Class::Day,
        Scene::Unclear => Class::Ask(Question::Class),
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
            Class::Ask(Question::Class)
        );
        assert_eq!(classify(&exp(-2.0), None, flat).unwrap(), Class::Night);
    }

    #[test]
    fn the_owners_class_wins_and_nothing_is_measured() {
        let never = || -> Result<Image> { panic!("rendered for a chosen class") };
        for class in [Class::Day, Class::Night, Class::Aurora] {
            let a = Some(Answer::Chosen(class));
            assert_eq!(classify(&exp(-2.0), a, never).unwrap(), class);
            assert_eq!(classify(&exp(14.0), a, never).unwrap(), class);
            assert!(!needs_check(&exp(-2.0), a));
        }
        assert_eq!(
            classify(&exp(-2.0), Some(Answer::Conflict), never).unwrap(),
            Class::Ask(Question::Class)
        );
    }

    #[test]
    fn an_earlier_night_answer_is_still_checked_for_aurora() {
        assert!(needs_check(&exp(5.0), Some(Answer::Night)));
        assert_eq!(
            classify(&exp(5.0), Some(Answer::Night), flat).unwrap(),
            Class::Night
        );
    }

    #[test]
    fn answers_from_tags() {
        let t = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(answer(&t(&[])), None);
        assert_eq!(
            answer(&t(&["photoflow|day or night|night"])),
            Some(Answer::Night)
        );
        assert_eq!(
            answer(&t(&["photoflow|day or night|day"])),
            Some(Answer::Chosen(Class::Day))
        );
        let both = t(&["photoflow|day or night|night", "photoflow|day or night|day"]);
        assert_eq!(answer(&both), Some(Answer::Conflict));
        assert_eq!(
            answer(&t(&["photoflow|chosen class|aurora"])),
            Some(Answer::Chosen(Class::Aurora))
        );
        // a chosen class wins over an earlier answer
        assert_eq!(
            answer(&t(&[
                "photoflow|day or night|day",
                "photoflow|chosen class|night"
            ])),
            Some(Answer::Chosen(Class::Night))
        );
        let two = t(&[
            "photoflow|chosen class|day",
            "photoflow|chosen class|aurora",
        ]);
        assert_eq!(answer(&two), Some(Answer::Conflict));
        assert_eq!(
            answer(&t(&["photoflow|chosen class|snow"])),
            Some(Answer::Conflict)
        );
    }
}
