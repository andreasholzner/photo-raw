# US-16 spike — exporting from Lua, and seeing a manual export

`run.sh` starts darktable with a **throwaway** configuration (a copy of yours, for the export
presets and styles) and a throwaway library, with copies of the edited raws you name; your own
library, configuration and photos are not touched. `spike.lua` then works by itself: it chooses
the export presets "Fotobuch" and "Fotobuch (neu)" by action, presses export, and logs every
`intermediate-export-image` event with the style setting at that moment.

```sh
spikes/us-16-export/run.sh <edited raw> [<edited raw> ...]   # each with its .xmp next to it
# close darktable when results/spike.log says "done"
```

`DARKTABLE` names another darktable binary. The exported JPEGs stay in the throwaway folder
(`fotobuch_exported/`). Results: journal, 2026-11-28 "US-16 spike". In the container it runs
under a virtual display (`xvfb-run`).
