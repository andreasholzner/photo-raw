//! Progress reports to photoflow's darktable script (US-28). The script names a file in
//! `PHOTOFLOW_PROGRESS`; after each step the program replaces its content with "done<TAB>total",
//! which the script reads while it waits. (Reading the program's output instead would block
//! darktable's Lua while the program runs.)

/// The environment variable naming the progress file.
pub const ENV: &str = "PHOTOFLOW_PROGRESS";

/// The file's content for `done` of `total` steps.
pub fn line(done: usize, total: usize) -> String {
    format!("{done}\t{total}\n")
}

/// Writes the progress for the script, if it asked for it; a failed write doesn't stop the run.
pub fn report(done: usize, total: usize) {
    if let Some(path) = std::env::var_os(ENV) {
        let _ = write(std::path::Path::new(&path), done, total);
    }
}

/// Replaces the file in one go, so the script never reads half a line.
fn write(path: &std::path::Path, done: usize, total: usize) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, line(done, total))?;
    std::fs::rename(&tmp, path)
}

/// Steps of stitching several sets, each set an equal share of the bar (US-28): `SCALE` steps in
/// all, of which set `set` of `sets` has reached step `step` of its `steps`.
pub const SCALE: usize = 1000;

pub fn stitch_done(set: usize, sets: usize, step: usize, steps: usize) -> usize {
    if sets == 0 || steps == 0 {
        return 0;
    }
    (SCALE * set + SCALE * step / steps) / sets
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_holds_the_last_step() {
        let dir = std::env::temp_dir().join(format!("photoflow-progress-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("progress");
        write(&file, 2, 11).unwrap();
        write(&file, 3, 11).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "3\t11\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn each_set_gets_an_equal_share() {
        // two sets: the first of 3 parts (6 steps), the second of 7 parts (10 steps)
        assert_eq!(stitch_done(0, 2, 0, 6), 0);
        assert_eq!(stitch_done(0, 2, 3, 6), 250);
        assert_eq!(stitch_done(0, 2, 6, 6), 500);
        assert_eq!(stitch_done(1, 2, 0, 10), 500);
        assert_eq!(stitch_done(1, 2, 5, 10), 750);
        assert_eq!(stitch_done(1, 2, 10, 10), SCALE);
        assert_eq!(stitch_done(0, 0, 0, 0), 0);
    }
}
