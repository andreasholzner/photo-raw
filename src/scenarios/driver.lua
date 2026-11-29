--[[
  photoflow self-test driver (US-20). Loaded only into the self-test's private darktable
  configuration, never into the owner's.

  photoflow writes commands to $PHOTOFLOW_SELFTEST_IPC/cmd-<n> (tab-separated: name, arguments)
  and waits for reply-<n> ("ok<TAB>result" or "error<TAB>message"). Images are addressed by the
  full path of their raw file. What works and what doesn't was found in the US-20 spike
  (journal 2026-11-24).
]]

local dt = require "darktable"
local ipc = os.getenv("PHOTOFLOW_SELFTEST_IPC")
if not ipc then return end

local TOUCH_TAG = "photoflow|selftest|touch"
local loaded = nil -- raw path of the image darktable last loaded into the darkroom

dt.register_event("photoflow_selftest", "darkroom-image-loaded", function(_, _, img)
  loaded = img.path .. "/" .. img.filename
end)

local function read(path)
  local f = io.open(path, "r"); if not f then return nil end
  local s = f:read("a"); f:close(); return s
end

local function write(path, text)
  local f = assert(io.open(path .. ".tmp", "w")); f:write(text); f:close()
  assert(os.rename(path .. ".tmp", path))
end

-- the photo at `path`: the original, not one of darktable's duplicates
local function image(path)
  for _, img in ipairs(dt.database) do
    if img.path .. "/" .. img.filename == path and img.duplicate_index == 0 then return img end
  end
  error("not in the library: " .. path)
end

-- the original and its duplicates (US-10)
local function versions(path)
  local out = {}
  for _, img in ipairs(dt.database) do
    if img.path .. "/" .. img.filename == path then out[#out + 1] = img end
  end
  return out
end

-- switching views happens in the background: wait until it's done
local function switch_to(view, name)
  if dt.gui.current_view().id == name then return end
  dt.gui.current_view(view)
  for _ = 1, 120 do
    if dt.gui.current_view().id == name then dt.control.sleep(1000); return end
    dt.control.sleep(500)
  end
  error("view didn't switch to " .. name .. " within 60 s")
end

local function lighttable() switch_to(dt.gui.views.lighttable, "lighttable") end

local commands = {}

-- import runs in the background: wait until the folder's images are in the library
function commands.import(dir)
  dt.database.import(dir)
  for _ = 1, 240 do
    for _, img in ipairs(dt.database) do
      if img.path == dir then dt.control.sleep(1000); return "" end
    end
    dt.control.sleep(500)
  end
  error("import of " .. dir .. " didn't finish within 120 s")
end

-- import of a folder of n photos: wait until all are in the library
function commands.import_n(dir, n)
  dt.database.import(dir)
  for _ = 1, 240 do
    local found = 0
    for _, img in ipairs(dt.database) do
      if img.path == dir then found = found + 1 end
    end
    if found >= tonumber(n) then dt.control.sleep(1000); return "" end
    dt.control.sleep(500)
  end
  error("import of " .. dir .. " didn't finish within 120 s")
end

-- photoflow's own script (darktable/lua/photoflow.lua) and its preferences
function commands.set_pref(name, kind, value)
  if kind == "bool" then value = (value == "1") end
  dt.preferences.write("photoflow", name, kind, value)
  return ""
end

function commands.photoflow_runs() return tostring(photoflow.runs) end

-- a run renders each day photo several times (US-9): allow 20 minutes
function commands.wait_photoflow(before)
  for _ = 1, 2400 do
    if photoflow.runs > tonumber(before) and not photoflow.busy then
      local err = photoflow.last_error or ""
      photoflow.last_error = nil
      return err
    end
    dt.control.sleep(500)
  end
  error("photoflow's script didn't finish within 20 minutes")
end

function commands.process(...)
  local images = {}
  for _, path in ipairs({ ... }) do images[#images + 1] = image(path) end
  photoflow.process(images)
  return ""
end

-- US-12: selection and photoflow's panorama actions
function commands.select(...)
  local images = {}
  for _, path in ipairs({ ... }) do images[#images + 1] = image(path) end
  photoflow.show_and_select(images); dt.control.sleep(500)
  return ""
end

function commands.selection()
  local out = {}
  for _, img in ipairs(dt.gui.selection()) do out[#out + 1] = img.path .. "/" .. img.filename end
  return table.concat(out, "\31")
end

local function sel()
  local out = {}
  for _, img in ipairs(dt.gui.selection()) do out[#out + 1] = img end
  return out
end

function commands.pano(action)
  if action == "mark" then photoflow.mark_set(sel())
  elseif action == "next" then return photoflow.select_next_proposal() or ""
  elseif action:sub(1, 7) == "choose:" then
    if not photoflow.select_proposal(action:sub(8)) then error("no proposal " .. action:sub(8)) end
  elseif action == "confirm" then photoflow.confirm_set(sel())
  elseif action == "reject" then photoflow.reject_set(sel())
  else error("unknown panorama action " .. action) end
  dt.control.sleep(500)
  return ""
end

-- US-14: the to-do panel. "show <photo>" shows the photo's folder and returns the panel's summary
-- ("done", or "<step>\t<count>" lines); "choose <step>", "press <button>" (returns whether the
-- tool was started), "summary", "started" (the sidecars of the last hand-over), "night_colours"
-- (the raws of the other photos whose night colour it carried), "rows" and "tooltip <button>"
-- (US-26: the buttons for the selected photos).
function commands.todo(action, arg)
  if action == "show" then
    local img = image(arg)
    photoflow.folder = img.film; photoflow.chosen = nil
    photoflow.show_folder(); dt.control.sleep(500)
    return photoflow.summary()
  elseif action == "choose" then
    photoflow.choose_step(arg); dt.control.sleep(500); return ""
  elseif action == "press" then
    local runs, before = photoflow.runs, photoflow.last_started
    photoflow.press(arg); dt.control.sleep(500)
    return tostring(photoflow.busy or photoflow.runs > runs or photoflow.last_started ~= before)
  elseif action == "summary" then
    return photoflow.summary()
  elseif action == "select" then
    dt.gui.selection({ image(arg) }); dt.control.sleep(500); return ""
  elseif action == "collection" then
    local out = {}
    for _, img in ipairs(dt.collection) do out[#out + 1] = img.path .. "/" .. img.filename end
    return table.concat(out, "\31")
  elseif action == "others" then
    local out = {}
    for _, o in ipairs(photoflow.other_films()) do
      out[#out + 1] = o.film.path .. "\t" .. o.steps .. "\t" .. o.photos
    end
    return table.concat(out, "\n")
  elseif action == "open_film" then
    for _, film in ipairs(dt.films) do
      if film.path == arg then photoflow.open_film(film); dt.control.sleep(500); return "" end
    end
    error("no film roll " .. arg)
  elseif action == "buttons" then
    -- what the panel shows for the selected photos: the line, then the buttons that can be pressed
    local shown = photoflow.shown or { active = {}, line = "" }
    local labels = {}
    for label, on in pairs(shown.active) do if on then labels[#labels + 1] = label end end
    table.sort(labels)
    return shown.line .. "\n" .. table.concat(labels, ", ")
  elseif action == "rows" then
    -- US-26: the rows of buttons for the selected photos, "<caption>\t<label>, <label>" each
    local out = {}
    for _, r in ipairs(photoflow.rows or {}) do
      out[#out + 1] = r.caption .. "\t" .. table.concat(r.labels, ", ")
    end
    return table.concat(out, "\n")
  elseif action == "tooltip" then
    return photoflow.tooltips[arg] or ""
  elseif action == "started" then
    return table.concat(photoflow.last_started or {}, "\31")
  elseif action == "night_colours" then
    return table.concat(photoflow.last_night_colours or {}, "\31")
  end
  error("unknown to-do action " .. tostring(action))
end

-- US-16: exporting. "button <label>" presses the panel's button and waits until its export has
-- finished (returns the script's error, if any); "manual <preset>" exports the selected photos
-- with darktable's export module, as the owner would, and waits until the script has checked
-- them; "last", "warnings", "style".
local function export_style()
  return dt.preferences.read("darktable", "plugins/lighttable/export/style", "string")
end

-- a full-size export takes up to a minute per photo here: allow 20 minutes
local function wait_until(done, what)
  for _ = 1, 2400 do
    if done() then return end
    dt.control.sleep(500)
  end
  error(what .. " didn't finish within 20 minutes")
end

function commands.export(action, arg)
  if action == "button" then
    local runs = photoflow.export_runs
    photoflow.last_error = nil
    photoflow.press(arg)
    wait_until(function() return photoflow.export_runs > runs and not photoflow.exporting end,
      "the export for print")
    local err = photoflow.last_error or ""
    photoflow.last_error = nil
    return err
  elseif action == "manual" then
    local n = #dt.gui.selection()
    if n == 0 then error("nothing selected") end
    dt.gui.action("lib/export/preset/" .. arg, 0, "", "activate", 1.0)
    dt.control.sleep(500)
    local checks, written = photoflow.export_checks, 0
    pcall(dt.destroy_event, "photoflow_selftest_export", "intermediate-export-image")
    dt.register_event("photoflow_selftest_export", "intermediate-export-image", function() written = written + 1 end)
    dt.gui.action("lib/export/start export", 0, "", "activate", 1.0)
    -- the script's check starts with the first photo written and ends after the last
    wait_until(function()
      return written >= n and (photoflow.export_checks > checks or export_style() ~= "photoflow Druck v1")
    end, "the manual export")
    dt.destroy_event("photoflow_selftest_export", "intermediate-export-image")
    return ""
  elseif action == "last" then
    return table.concat(photoflow.last_export, "\n")
  elseif action == "warnings" then
    return tostring(photoflow.warnings) .. "\t" .. (photoflow.last_warning or "")
  elseif action == "style" then
    return export_style()
  end
  error("unknown export action " .. tostring(action))
end

-- US-8: rating and red colour label of a photo ("<rating>\t0|1")
function commands.meta(path, rating, red)
  local img = image(path)
  if rating then img.rating = tonumber(rating); img.red = (red == "1") end
  return tostring(img.rating) .. "\t" .. (img.red and "1" or "0")
end

function commands.tag_photo(path, name) image(path):attach_tag(dt.tags.create(name)); return "" end

-- US-10: darktable's duplicates of a photo
function commands.versions(path)
  local out = {}
  for _, img in ipairs(versions(path)) do
    local tags = {}
    for _, t in ipairs(img:get_tags()) do tags[#tags + 1] = t.name end
    out[#out + 1] = img.sidecar .. "\t" .. img.duplicate_index .. "\t" .. table.concat(tags, "\31")
  end
  return table.concat(out, "\30")
end

function commands.process_versions(path)
  local images = versions(path)
  photoflow.process(images)
  return ""
end

function commands.apply_style_version(name, path, index)
  for _, img in ipairs(versions(path)) do
    if img.duplicate_index == tonumber(index) then
      for _, st in ipairs(dt.styles) do
        if st.name == name then dt.styles.apply(st, img); return "" end
      end
      error("no style " .. name)
    end
  end
  error("no version " .. index .. " of " .. path)
end

-- US-17: "styles" (darktable's style names), "program" (the program photoflow's script runs),
-- "before" (darktable's styles before the script's import), "imported" (the styles it imported)
function commands.installed(what)
  if what == "styles" then
    local out = {}
    for _, st in ipairs(dt.styles) do out[#out + 1] = st.name end
    return table.concat(out, "\31")
  elseif what == "program" then
    return photoflow.program()
  elseif what == "before" then
    return table.concat(photoflow.styles_before, "\31")
  elseif what == "imported" then
    return table.concat(photoflow.styles_imported, "\31")
  end
  error("unknown: " .. tostring(what))
end

function commands.tags_of(path)
  local out = {}
  for _, t in ipairs(image(path):get_tags()) do out[#out + 1] = t.name end
  return table.concat(out, "\31")
end

local PROCESSED = { "photoflow|class|", "photoflow|open|", "photoflow|left alone|" }

function commands.processed()
  local out = {}
  for _, img in ipairs(dt.database) do
    for _, t in ipairs(img:get_tags()) do
      local hit = false
      for _, p in ipairs(PROCESSED) do
        if t.name:sub(1, #p) == p then hit = true; break end
      end
      if hit then out[#out + 1] = img.path .. "/" .. img.filename; break end
    end
  end
  return table.concat(out, "\31")
end

function commands.state(path)
  local img = image(path)
  local tags = {}
  for _, t in ipairs(img:get_tags()) do tags[#tags + 1] = t.name end
  return (img.is_altered and "1" or "0") .. "\t" .. dt.gui.current_view().id .. "\t" .. table.concat(tags, "\31")
end

function commands.apply_sidecar(path, xmp) return tostring(image(path):apply_sidecar(xmp)) end

-- a tag change makes darktable write the sidecar at once
function commands.touch(path)
  local img = image(path)
  local tag = dt.tags.create(TOUCH_TAG)
  img:attach_tag(tag); img:detach_tag(tag)
  return ""
end

function commands.tag(path, name) image(path):attach_tag(dt.tags.create(name)); return "" end

function commands.untag(path, prefix)
  local img = image(path)
  for _, t in ipairs(img:get_tags()) do
    if t.name:sub(1, #prefix) == prefix then img:detach_tag(t) end
  end
  return ""
end

function commands.import_style(file) dt.styles.import(file); return "" end

function commands.apply_style(name, path)
  for _, st in ipairs(dt.styles) do
    if st.name == name then dt.styles.apply(st, image(path)); return "" end
  end
  error("no style " .. name)
end

-- The darkroom opens the image darktable acts on: it has to be in the lighttable's collection.
-- With a mouse pointer inside darktable's window that is the image darktable last had "under the
-- mouse" — after leaving the darkroom, the previous photo — not the selected one (hence the
-- virtual screen); switching the darkroom to the right image afterwards didn't make the following
-- changes land on it. Acting before darktable has loaded the image crashed it in the spike: wait
-- for the event.
function commands.darkroom(path)
  local img = image(path)
  lighttable()
  local rule = dt.gui.libs.collect.new_rule()
  rule.mode = "DT_LIB_COLLECT_MODE_AND"; rule.item = "DT_COLLECTION_PROP_FILMROLL"; rule.data = img.path
  dt.gui.libs.collect.filter({ rule })
  dt.gui.selection({ img })
  dt.control.sleep(1000)
  loaded = nil
  dt.gui.current_view(dt.gui.views.darkroom)
  for _ = 1, 240 do
    if loaded == path then dt.control.sleep(3000); return "" end
    if loaded then
      error("darktable opened " .. loaded .. " instead of " .. path)
    end
    dt.control.sleep(500)
  end
  error("darkroom didn't load " .. path .. " within 120 s (view: " .. dt.gui.current_view().id .. ")")
end

function commands.lighttable() lighttable(); return "" end

function commands.action(path, element, effect, size)
  return tostring(dt.gui.action(path, element, effect, tonumber(size)))
end

local function split(s)
  local out = {}
  for field in (s .. "\t"):gmatch("([^\t]*)\t") do out[#out + 1] = field end
  return out
end

dt.control.dispatch(function()
  dt.control.sleep(2000)
  write(ipc .. "/ready", dt.configuration.version)
  local n = 1
  while true do
    local cmd = read(ipc .. "/cmd-" .. n)
    if cmd then
      local args = split(cmd)
      local name = table.remove(args, 1)
      local f = commands[name]
      local ok, result = pcall(function()
        if not f then error("unknown command " .. name) end
        return f(table.unpack(args))
      end)
      write(ipc .. "/reply-" .. n, (ok and "ok\t" or "error\t") .. tostring(result))
      n = n + 1
    else
      dt.control.sleep(200)
    end
  end
end)
