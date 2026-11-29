--[[
  US-16 spike: can a Lua script export with the owner's export presets, and see a manual export
  and the style it used? Started by run.sh with a throwaway configuration and library — never the
  owner's.

  Environment: PHOTOFLOW_SPIKE_PHOTOS = folder of edited raws with their sidecars;
  PHOTOFLOW_SPIKE_RESULTS = folder for the log.
  Steps:
    1 import; what darktable reports about the export settings
    2 choosing an export preset by action
    3 "manual" export (the export button) of all photos, once with each preset: the event per
      photo, the style read while it runs, the act-on images while it runs
    4 two exports one after the other with different presets (the button's two groups)
    5 a style set through the preferences instead of a preset
    6 does a Lua write_image trigger the event?
]]

local dt = require "darktable"
local photos = os.getenv("PHOTOFLOW_SPIKE_PHOTOS")
local results = os.getenv("PHOTOFLOW_SPIKE_RESULTS")
if not photos or not results then return end
local LOG = results .. "/spike.log"
local T0 = os.time()

local function log(fmt, ...)
  local f = io.open(LOG, "a")
  f:write(string.format("%4ds ", os.time() - T0) .. string.format(fmt, ...) .. "\n"); f:close()
end

local function try(label, f)
  local ok, r = pcall(f)
  log("%s -> %s %s", label, ok and "ok" or "ERROR", tostring(r))
  return ok, r
end

local function pref(key) return dt.preferences.read("darktable", key, "string") end
local function export_settings(label)
  log("%s: style=%q append=%s format=%s storage=%s dir=%q", label,
    pref("plugins/lighttable/export/style"), pref("plugins/lighttable/export/style_append"),
    pref("plugins/lighttable/export/format_name"), pref("plugins/lighttable/export/storage_name"),
    pref("plugins/imageio/storage/disk/file_directory"))
end

local events = 0
dt.register_event("spike16", "intermediate-export-image",
  function(_, image, filename, format, storage)
    events = events + 1
    local ok, acts = pcall(function() return #dt.gui.action_images end)
    log("EVENT %d: %s -> %s | format=%s storage=%s | style now=%q | action_images=%s selection=%d",
      events, image.filename, filename, tostring(format and format.extension),
      tostring(storage and storage.name), pref("plugins/lighttable/export/style"),
      ok and tostring(acts) or "error", #dt.gui.selection())
  end)

local function wait_events(n, label)
  local t = os.time()
  for _ = 1, 1800 do
    if events >= n then log("%s: %d events after %d s", label, events, os.time() - t); return true end
    dt.control.sleep(500)
  end
  log("%s: only %d of %d events within 15 min", label, events, n); return false
end

-- effect "activate" for a preset entry; returns what dt.gui.action returns
local function choose_preset(name)
  for _, path in ipairs({ "lib/export/preset/" .. name, "lib/export/presets/" .. name }) do
    local before = pref("plugins/lighttable/export/style")
    local ok, r = pcall(dt.gui.action, path, 0, "", "activate", 1.0)
    dt.control.sleep(1000)
    log("preset action %q -> %s %s, style %q -> %q", path, ok and "ok" or "ERROR", tostring(r),
      before, pref("plugins/lighttable/export/style"))
    if ok then return path end
  end
end

local function press_export()
  return try("press export", function()
    return dt.gui.action("lib/export/start export", 0, "", "activate", 1.0)
  end)
end

dt.control.dispatch(function()
  dt.control.sleep(3000)
  log("start: darktable %s, Lua API %s", dt.configuration.version, dt.configuration.api_version_string)
  dt.database.import(photos)
  dt.control.sleep(5000)
  local imgs = {}
  for _, img in ipairs(dt.database) do imgs[#imgs + 1] = img end
  table.sort(imgs, function(a, b) return a.filename < b.filename end)
  for _, img in ipairs(imgs) do log("imported %s altered=%s", img.filename, tostring(img.is_altered)) end
  local rule = dt.gui.libs.collect.new_rule()
  rule.mode = "DT_LIB_COLLECT_MODE_AND"; rule.item = "DT_COLLECTION_PROP_FILMROLL"; rule.data = imgs[1].film.path
  dt.gui.libs.collect.filter({ rule })
  dt.control.sleep(2000)
  export_settings("1 at start")
  try("1 export lib", function() return tostring(dt.gui.libs.export) end)

  -- 2: presets by action
  choose_preset("Fotobuch")
  export_settings("2 after Fotobuch")
  choose_preset("Fotobuch (neu)")
  export_settings("2 after Fotobuch (neu)")

  -- 3: the export button on all photos, once per preset, each export finished before the next
  for _, preset in ipairs({ "Fotobuch", "Fotobuch (neu)" }) do
    local start = events
    choose_preset(preset)
    dt.gui.selection(imgs)
    dt.control.sleep(1000)
    log("3 %s: selected %d, action_images %d", preset, #dt.gui.selection(), #dt.gui.action_images)
    press_export()
    -- the selection changes while the export runs, as it may when the owner goes on working
    dt.control.sleep(2000)
    dt.gui.selection({ imgs[1] })
    wait_events(start + #imgs, "3 " .. preset)
  end

  -- 4: two exports right after each other, different presets (the button's two groups)
  local start = events
  choose_preset("Fotobuch")
  dt.gui.selection({ imgs[2] })
  dt.control.sleep(500)
  press_export()
  choose_preset("Fotobuch (neu)")
  dt.gui.selection({ imgs[1] })
  dt.control.sleep(500)
  press_export()
  wait_events(start + 2, "4 two exports")

  -- 5: the style through the preferences instead of a preset (run 1: the write changes nothing)
  try("5 write style pref", function()
    dt.preferences.write("darktable", "plugins/lighttable/export/style", "string", "Aufhellung Druck")
  end)
  export_settings("5 after writing the pref")

  -- 6: Lua's own write_image
  start = events
  try("6 write_image", function()
    local f = dt.new_format("jpeg")
    return f:write_image(imgs[1], photos .. "/lua_write_image.jpg", false)
  end)
  dt.control.sleep(5000)
  log("6 events from write_image: %d", events - start)
  export_settings("end")
  log("done — you can close darktable now")
end)
