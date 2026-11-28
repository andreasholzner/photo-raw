//! `photoflow status` (US-25): the open steps of every folder, read from darktable's library
//! without darktable running.
//!
//! darktable's library is the home of the photo state (ADR-0001): the open steps are its tags
//! (ADR-0002). The library is only read, never written (US-17); while darktable runs and holds
//! it locked, a copy is read instead.

use crate::process::{CLASS_TAG, LEFT_TAG, OPEN_TAG};
use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Tag on photos the owner doesn't use the tool on (US-25); the panel's "leave this film roll
/// out" sets it on a whole film roll.
pub const LEFT_OUT_TAG: &str = "photoflow|left out";

/// One folder (darktable's film roll) and what the tool knows about its photos.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Folder {
    pub path: String,
    pub photos: usize,
    /// Photos the tool has processed: they carry a class, an open step or a report.
    pub processed: usize,
    /// Photos not processed that are left out: tagged so, or taken before the cut-off date.
    pub left_out: usize,
    /// Open step → number of photos it lists.
    pub steps: BTreeMap<String, usize>,
}

/// What a folder needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Open,
    Done,
    NotProcessed,
    LeftOut,
}

impl Folder {
    /// Photos neither processed nor left out.
    pub fn unprocessed(&self) -> usize {
        self.photos - self.processed - self.left_out
    }

    pub fn state(&self) -> State {
        if !self.steps.is_empty() {
            State::Open
        } else if self.processed > 0 {
            State::Done
        } else if self.unprocessed() == 0 {
            State::LeftOut
        } else {
            State::NotProcessed
        }
    }
}

/// One row of the library query: folder, photo id, when it was taken (darktable's time), and one
/// of its photoflow tags.
pub type Row = (String, i64, Option<i64>, Option<String>);

/// A photo of the library: when it was taken (darktable's time) and its photoflow tags.
type Photo = (Option<i64>, Vec<String>);

/// darktable's time (microseconds since 0001-01-01) at the start of a day.
pub fn darktable_time((y, m, d): (i32, u32, u32)) -> i64 {
    // days from civil (Howard Hinnant's algorithm)
    let days = |y: i32, m: u32, d: u32| -> i64 {
        let y = i64::from(if m <= 2 { y - 1 } else { y });
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let m = i64::from(m);
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(d) - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe
    };
    (days(y, m, d) - days(1, 1, 1)) * 86_400 * 1_000_000
}

/// Folders from the library's rows, sorted by path; photos taken before `cutoff` (darktable's
/// time) are left out, and so are photos without a capture date in a folder whose photos all are.
pub fn summarize(rows: impl IntoIterator<Item = Row>, cutoff: Option<i64>) -> Vec<Folder> {
    let mut photos: BTreeMap<String, BTreeMap<i64, Photo>> = BTreeMap::new();
    for (folder, id, taken, tag) in rows {
        let p = photos.entry(folder).or_default().entry(id).or_default();
        p.0 = p.0.or(taken);
        p.1.extend(tag);
    }
    photos
        .into_iter()
        .map(|(path, images)| {
            let mut f = Folder {
                path,
                photos: images.len(),
                ..Default::default()
            };
            // photos without a capture date (stitched panoramas) count as taken at the
            // folder's latest capture date
            let latest = images.values().filter_map(|(t, _)| *t).max();
            for (taken, tags) in images.values() {
                let taken = &taken.or(latest);
                let processed = tags.iter().any(|t| {
                    [CLASS_TAG, OPEN_TAG, LEFT_TAG]
                        .iter()
                        .any(|p| t.starts_with(p))
                });
                let old = matches!((taken, cutoff), (Some(t), Some(c)) if t < &c);
                let left_out = !processed && (old || tags.iter().any(|t| t == LEFT_OUT_TAG));
                f.processed += usize::from(processed);
                f.left_out += usize::from(left_out);
                for t in tags {
                    if let Some(step) = t.strip_prefix(OPEN_TAG) {
                        *f.steps.entry(step.to_string()).or_default() += 1;
                    }
                }
            }
            f
        })
        .collect()
}

fn photos(n: usize) -> String {
    format!("{n} photo{}", if n == 1 { "" } else { "s" })
}

fn folders(n: usize) -> String {
    format!("{n} folder{}", if n == 1 { "" } else { "s" })
}

/// The report; folder paths are shown relative to `root` where they lie below it. With `all`,
/// the folders that are done, not processed yet or left out are listed by name too.
pub fn format(list: &[Folder], root: &Path, all: bool) -> String {
    let name = |f: &Folder| {
        let p = Path::new(&f.path);
        let shown = p.strip_prefix(root).unwrap_or(p).display().to_string();
        let missing = f.unprocessed();
        if f.processed > 0 && missing > 0 {
            format!("{shown} ({} not processed)", photos(missing))
        } else {
            shown
        }
    };
    let group = |s: State| -> Vec<&Folder> { list.iter().filter(|f| f.state() == s).collect() };
    let (open, done, not_processed, left_out) = (
        group(State::Open),
        group(State::Done),
        group(State::NotProcessed),
        group(State::LeftOut),
    );
    let mut out = String::new();
    if open.is_empty() {
        out.push_str("No open steps.\n");
    } else {
        out.push_str("Open steps:\n");
        for f in &open {
            out.push_str(&format!("  {}\n", name(f)));
            for (step, n) in &f.steps {
                out.push_str(&format!("    {step}: {}\n", photos(*n)));
            }
        }
    }
    if all {
        for (title, group) in [
            ("Done", &done),
            ("Not processed yet", &not_processed),
            ("Left out", &left_out),
        ] {
            if !group.is_empty() {
                out.push_str(&format!("\n{title}:\n"));
                for f in group.iter() {
                    out.push_str(&format!("  {}\n", name(f)));
                }
            }
        }
    }
    out.push_str(&format!(
        "\n{} with open steps, {} done, {} not processed yet, {} left out.\n",
        folders(open.len()),
        done.len(),
        not_processed.len(),
        left_out.len()
    ));
    out
}

const QUERY: &str = "
    SELECT f.folder, i.id, i.datetime_taken, t.name
    FROM images i
    JOIN film_rolls f ON f.id = i.film_id
    LEFT JOIN tagged_images ti ON ti.imgid = i.id
    LEFT JOIN data.tags t ON t.id = ti.tagid AND t.name LIKE 'photoflow|%'";

fn query(library: &Path, data: &Path) -> rusqlite::Result<Vec<Row>> {
    let uri = |p: &Path| format!("file:{}?mode=ro", p.display());
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI;
    let db = rusqlite::Connection::open_with_flags(uri(library), flags)?;
    db.busy_timeout(std::time::Duration::from_secs(2))?;
    db.execute("ATTACH DATABASE ?1 AS data", [uri(data)])?;
    let mut stmt = db.prepare(QUERY)?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
    rows.collect()
}

/// Reads the folders from darktable's library in `config_dir` (library.db and data.db); photos
/// taken before `cutoff` are left out.
pub fn read(config_dir: &Path, cutoff: Option<(i32, u32, u32)>) -> Result<Vec<Folder>> {
    let library = config_dir.join("library.db");
    let data = config_dir.join("data.db");
    for db in [&library, &data] {
        anyhow::ensure!(db.is_file(), "no darktable library at {}", db.display());
    }
    let rows = match query(&library, &data) {
        Ok(rows) => rows,
        // darktable holds its databases locked while it runs: read a copy
        Err(e) if is_locked(&e) => {
            let copy = copy_dbs(&library, &data)?;
            let rows = query(&copy.join("library.db"), &copy.join("data.db"));
            let _ = std::fs::remove_dir_all(&copy);
            rows.context("cannot read the copy of darktable's library")?
        }
        Err(e) => {
            return Err(e).with_context(|| format!("cannot read {}", library.display()));
        }
    };
    Ok(summarize(rows, cutoff.map(darktable_time)))
}

pub fn is_locked(e: &rusqlite::Error) -> bool {
    matches!(
        e.sqlite_error_code(),
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
    )
}

fn copy_dbs(library: &Path, data: &Path) -> Result<PathBuf> {
    let dir = std::env::temp_dir().join(format!("photoflow-status-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    for (from, name) in [(library, "library.db"), (data, "data.db")] {
        std::fs::copy(from, dir.join(name))
            .with_context(|| format!("cannot copy {}", from.display()))?;
        let wal = PathBuf::from(format!("{}-wal", from.display()));
        if wal.is_file() {
            std::fs::copy(&wal, dir.join(format!("{name}-wal")))?;
        }
    }
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(f: &str, id: i64, tag: Option<&str>) -> Row {
        (f.to_string(), id, None, tag.map(String::from))
    }

    #[test]
    fn darktable_time_matches_the_library() {
        // DSC00018.ARW in the owner's library: 63657756900000000, taken 2018-03-27 14:15:00
        let t = 63_657_756_900_000_000;
        assert!(darktable_time((2018, 3, 27)) + 51_300_000_000 == t);
    }

    #[test]
    fn photos_without_photoflow_tags_count_as_not_processed() {
        let list = summarize(
            [
                row("/p/a", 1, Some("photoflow|class|day")),
                row("/p/a", 2, None),
                row("/p/b", 3, None),
            ],
            None,
        );
        assert_eq!(list[0].photos, 2);
        assert_eq!(list[0].processed, 1);
        assert_eq!(list[1].processed, 0);
    }
}
