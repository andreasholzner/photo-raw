#!/usr/bin/env bash
# US-16 spike: exports from Lua and watches exports, with a throwaway configuration and library,
# so your own library, configuration and photos are never touched.
# usage: run.sh <edited raw> [<edited raw> ...]   (each with its .xmp next to it)
# Results (log) go to results/ next to this script; the exported JPEGs stay in the throwaway folder.
set -euo pipefail
[ $# -ge 1 ] || { echo "usage: $0 <edited raw> [...]"; exit 1; }
here=$(cd "$(dirname "$0")" && pwd)
own=${DARKTABLE_CONFIG:-$HOME/.config/darktable}
work=$(mktemp -d /tmp/photoflow-spike16.XXXXXX)
mkdir -p "$work/config/lua" "$work/photos" "$here/results"
rm -f "$here/results/"*
cp "$own/darktablerc" "$own/data.db" "$work/config/"          # export presets and styles
[ -f "$own/shortcutsrc" ] && cp "$own/shortcutsrc" "$work/config/"
[ -d "$own/color" ] && cp -r "$own/color" "$work/config/"
cp "$here/spike.lua" "$work/config/lua/"
echo 'require "spike"' > "$work/config/luarc"
for raw in "$@"; do
  [ -f "$raw.xmp" ] || { echo "$raw has no .xmp next to it"; exit 1; }
  cp "$raw" "$raw.xmp" "$work/photos/"
done
echo "Starting darktable (throwaway config in $work); it works by itself. Close it when"
echo "results/spike.log says 'done'."
PHOTOFLOW_SPIKE_PHOTOS="$work/photos" PHOTOFLOW_SPIKE_RESULTS="$here/results" \
  "${DARKTABLE:-darktable}" --configdir "$work/config" --library "$work/config/library.db" || true
echo "Finished. Results in $here/results; exports in $work/photos/fotobuch_exported."
