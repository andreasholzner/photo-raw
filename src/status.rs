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

/// One folder (darktable's film roll) and what the tool knows about its photos.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Folder {
    pub path: String,
    pub photos: usize,
    /// Photos the tool has processed: they carry a class, an open step or a report.
    pub processed: usize,
    /// Open step → number of photos it lists.
    pub steps: BTreeMap<String, usize>,
}

/// Folders from (folder, photo id, one of the photo's tags) rows, sorted by path.
pub fn summarize(rows: impl IntoIterator<Item = (String, i64, Option<String>)>) -> Vec<Folder> {
    let mut photos: BTreeMap<String, BTreeMap<i64, Vec<String>>> = BTreeMap::new();
    for (folder, id, tag) in rows {
        let tags = photos.entry(folder).or_default().entry(id).or_default();
        tags.extend(tag);
    }
    photos
        .into_iter()
        .map(|(path, images)| {
            let mut f = Folder {
                path,
                photos: images.len(),
                ..Default::default()
            };
            for tags in images.values() {
                let processed = tags.iter().any(|t| {
                    [CLASS_TAG, OPEN_TAG, LEFT_TAG]
                        .iter()
                        .any(|p| t.starts_with(p))
                });
                f.processed += usize::from(processed);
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
/// the folders that are done or not processed yet are listed by name too.
pub fn format(list: &[Folder], root: &Path, all: bool) -> String {
    let name = |f: &Folder| {
        let p = Path::new(&f.path);
        let shown = p.strip_prefix(root).unwrap_or(p).display().to_string();
        let missing = f.photos - f.processed;
        if f.processed > 0 && missing > 0 {
            format!("{shown} ({} not processed)", photos(missing))
        } else {
            shown
        }
    };
    let open: Vec<&Folder> = list.iter().filter(|f| !f.steps.is_empty()).collect();
    let not_processed: Vec<&Folder> = list.iter().filter(|f| f.processed == 0).collect();
    let done: Vec<&Folder> = list
        .iter()
        .filter(|f| f.processed > 0 && f.steps.is_empty())
        .collect();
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
        for (title, group) in [("Done", &done), ("Not processed yet", &not_processed)] {
            if !group.is_empty() {
                out.push_str(&format!("\n{title}:\n"));
                for f in group.iter() {
                    out.push_str(&format!("  {}\n", name(f)));
                }
            }
        }
    }
    out.push_str(&format!(
        "\n{} with open steps, {} done, {} not processed yet.\n",
        folders(open.len()),
        done.len(),
        not_processed.len()
    ));
    out
}

const QUERY: &str = "
    SELECT f.folder, i.id, t.name
    FROM images i
    JOIN film_rolls f ON f.id = i.film_id
    LEFT JOIN tagged_images ti ON ti.imgid = i.id
    LEFT JOIN data.tags t ON t.id = ti.tagid AND t.name LIKE 'photoflow|%'";

fn query(library: &Path, data: &Path) -> rusqlite::Result<Vec<(String, i64, Option<String>)>> {
    let uri = |p: &Path| format!("file:{}?mode=ro", p.display());
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI;
    let db = rusqlite::Connection::open_with_flags(uri(library), flags)?;
    db.busy_timeout(std::time::Duration::from_secs(2))?;
    db.execute("ATTACH DATABASE ?1 AS data", [uri(data)])?;
    let mut stmt = db.prepare(QUERY)?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    rows.collect()
}

/// Reads the folders from darktable's library in `config_dir` (library.db and data.db).
pub fn read(config_dir: &Path) -> Result<Vec<Folder>> {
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
    Ok(summarize(rows))
}

fn is_locked(e: &rusqlite::Error) -> bool {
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

    fn row(f: &str, id: i64, tag: Option<&str>) -> (String, i64, Option<String>) {
        (f.to_string(), id, tag.map(String::from))
    }

    #[test]
    fn photos_without_photoflow_tags_count_as_not_processed() {
        let list = summarize([
            row("/p/a", 1, Some("photoflow|class|day")),
            row("/p/a", 2, None),
            row("/p/b", 3, None),
        ]);
        assert_eq!(list[0].photos, 2);
        assert_eq!(list[0].processed, 1);
        assert_eq!(list[1].processed, 0);
    }
}
