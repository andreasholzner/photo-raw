# photoflow

Automation around [darktable](https://www.darktable.org/) for the repetitive parts of raw
editing. darktable stays the editor; photoflow prepares edits and keeps track of open steps.

Requirements, decisions and background: [docs/](docs/) — start with
[docs/requirements.md](docs/requirements.md).

## Install and update

```sh
./install.sh
```

does the same as

```sh
cargo build --release
cp target/release/photoflow ~/.local/bin/   # or anywhere else in $PATH
photoflow setup
```

`photoflow setup` installs the darktable script (`~/.config/darktable/lua/photoflow.lua`, loaded
from `luarc`) with the path of the program it was run from, and puts photoflow's styles into
`~/.config/darktable/photoflow-styles/`; darktable imports the ones it doesn't have yet when it
starts. It colours the panel's warning through darktable's `user.css`, and lists the programs
photoflow runs and whether it found them, with their paths. Each check and action is marked
`[ OK ]` or `[FAIL]`. Without a configuration it writes an example one. Quit darktable before
running it (setup says so if darktable is running). To update, copy the new program over the
old one and run `photoflow setup` again.

Needs `darktable-cli` (same version as the darktable you edit with) and, for stitching
panoramas, hugin's command-line tools (`pto_gen`, `hugin_executor`).

## Configuration

`~/.config/photoflow/config.toml` (or `--config <file>`):

```toml
photo_root = "~/Pictures/raw"   # folder that contains the trip folders
```

Optional settings and their defaults: run any command without a configuration to see a
commented example (e.g. the paths of `darktable-cli` and `darktable`).

## Self-test

Run it after every darktable upgrade, and after changes to presets or styles. It checks two
things:

- **Rendering:** darktable still renders a fixed set of your edited photos
  ([data/reference-set.toml](data/reference-set.toml)) as before — and the tool's own day edit of
  each day photo of the set (`tool-*.png`) as before.
- **darktable's behaviour:** the scenarios tagged `@darktable-cli` and `@darktable` in
  [features/](features/) — the things photoflow relies on, such as recognising aurora on a
  render, recognising its own edits and leaving yours alone.

```sh
photoflow selftest init       # once: render the set and store it as the reference
photoflow selftest run        # render and compare, then run the darktable scenarios
photoflow selftest scenarios  # only the darktable scenarios (about 10 minutes)
photoflow selftest scenarios --only snow  # only scenarios whose name, rule, feature or file contains "snow"
photoflow selftest accept     # make the last renders the new reference (intended changes)
```

Renders are stored in `~/.local/share/photoflow/selftest/` (`reference/`, `current/`), as PNGs
you can open side by side. darktable-cli runs with a private copy of your darktable
configuration and an in-memory library.

The `@darktable-cli` scenarios render a few photos of the reference set small, with
darktable-cli, and look for their horizons (a few minutes; the first run downloads the sky
model, see below). For the other scenarios darktable runs for about 10 minutes on a
virtual screen (needs `xvfb-run`, Manjaro package `xorg-server-xvfb`): nothing shows on your
desktop, and it ends by itself. Your own darktable can stay open meanwhile. It runs with a
private copy of your configuration, its own library and copies of one raw of the reference set.
Scenarios that can't run unattended are listed at the end as manual checks. Your library,
configuration and photos are not touched by either part.

## Status

```sh
photoflow status          # folders with open steps, and what is open in each
photoflow status --all    # also the folders that are done or not processed yet
```

reads darktable's library (only reads it; also while darktable is open) and lists the open steps
per folder. Folders below the photo root are shown by their name there.

Folders you don't use photoflow on count as "left out", not as "not processed yet": photos taken
before `leave_out_before = "YYYY-MM-DD"` in the configuration (photos without a capture date,
such as stitched panoramas, follow their folder), and photos tagged `photoflow|left out`; the
to-do panel's button "leave this film roll out" tags a whole film roll, "take this film roll back
in" removes the tag again. The to-do panel uses the same rules.

## Horizon

```sh
photoflow horizon --preview /tmp/horizon photo1.ARW photo2.ARW
```

prints where the land meets the sky in each photo, as fractions of the frame height from the
top, and with `--preview` writes a PNG per photo (sky tinted blue, skyline yellow). It uses a sky
segmentation model ([SkyWater-Seg](https://huggingface.co/Realcat/skywater_seg), MIT licence),
downloaded once with `curl` (95 MB) into `~/.local/share/photoflow/models/`; it runs on the CPU,
about 10 s per photo.

## darktable script

`darktable/lua/photoflow.lua` hands photos over to `photoflow process`: newly imported photos
at once (can be switched off in darktable's preferences, "lua options"), others with the
shortcut "photoflow: process photos". It sorts photos into day, night and aurora, edits them
(night photos with a bright sky — twilight, blue hour — get the open step "night: check look"
instead), and records open steps and reports as tags
(`photoflow|class|…`, `photoflow|open|…`, `photoflow|left alone|…`). Aurora photos get their
sky colour per night (`photoflow|night colour|neutral` or `…|violet` on any photo of the night,
`photoflow|sky colour|…` for a single photo); an undecided night gets comparison duplicates in
the other colour, which the tool removes once the night is decided, unless they were changed.
`photoflow setup` installs it (see above).

## darktable setup

One-time steps in darktable (styles, export presets): [docs/darktable-setup.md](docs/darktable-setup.md).
