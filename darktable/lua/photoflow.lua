--[[
  photoflow's darktable script (US-8): hands photos over to the photoflow program and carries out
  its plan in darktable.

  Which photos are handed over: the newly imported ones (can be switched off in darktable's
  preferences, "lua options"), or the ones the owner starts the tool on with the shortcut
  "photoflow: process photos" (the photos darktable acts on: hovered or selected).

  For each run the script makes darktable rewrite the photos' sidecars, writes a hand-over file
  (what darktable knows about each photo), runs `photoflow process` in the background and applies
  the plan it writes, so darktable stays the only writer of its library and of the
  sidecars (ADR-0001, ADR-0002): darktable applies the tool's edits (`apply_sidecar`) and attaches its
  tags. File formats: see the photoflow source, src/process.rs.

  The to-do panel (US-14) in the lighttable lists the open steps of the folder on screen and
  carries the buttons that answer or finish them; its last button exports the selected photos for
  print, each with the preset its edit needs (US-16), and a manual export that sharpens an edit
  twice is reported.

  Installed by `photoflow setup` (US-17), which writes this script, records the program's path
  in INSTALLED below and puts photoflow's styles next to it; the script imports the styles that
  darktable doesn't have yet when darktable starts.
]]

local dt = require "darktable"

local MODULE = "photoflow"
local TOUCH_TAG = "photoflow|touch"
local CLEARED = { "photoflow|class|", "photoflow|open|", "photoflow|left alone|" }
local EDIT = "photoflow|edit|"
local INSTALLED = nil -- the program's path, set by photoflow setup
local STYLES_DIR = "photoflow-styles" -- in darktable's configuration directory

dt.preferences.register(MODULE, "binary", "string", "photoflow: program",
  "path of the photoflow program; empty: the one photoflow setup was run with", "")
dt.preferences.register(MODULE, "config", "string", "photoflow: configuration file",
  "empty: photoflow's default (~/.config/photoflow/config.toml)", "")
dt.preferences.register(MODULE, "after_import", "bool", "photoflow: process imported photos",
  "hand newly imported photos over to photoflow", true)

-- the self-test drives the script through this table
local M = { busy = false, runs = 0, last_error = nil }
photoflow = M

local function read(path)
  local f = io.open(path, "r"); if not f then return nil end
  local s = f:read("a"); f:close(); return s
end

local function quote(s) return "'" .. tostring(s):gsub("'", "'\\''") .. "'" end

local function raw_path(img) return img.path .. "/" .. img.filename end

local function has_prefix(s, p) return s:sub(1, #p) == p end

--- The photoflow program the script runs.
function M.program()
  local p = dt.preferences.read(MODULE, "binary", "string")
  if p ~= "" and p ~= "photoflow" then return p end
  return INSTALLED or "photoflow"
end

--- Imports the styles photoflow setup put next to the script that darktable doesn't have yet;
--- their names carry a version, so a changed style comes in under a new name and the owner's
--- styles and older versions stay untouched. Returns the names imported.
function M.import_styles()
  local dir = dt.configuration.config_dir .. "/" .. STYLES_DIR
  local have, imported = {}, {}
  M.styles_before = {}
  for _, st in ipairs(dt.styles) do have[st.name] = true; M.styles_before[#M.styles_before + 1] = st.name end
  local ls = io.popen("ls -1 " .. quote(dir) .. " 2>/dev/null")
  if not ls then return imported end
  for file in ls:lines() do
    local name = file:match("^(.*)%.dtstyle$")
    if name and not have[name] then
      local ok, err = pcall(dt.styles.import, dir .. "/" .. file)
      if ok then imported[#imported + 1] = name
      else dt.print_error("photoflow: cannot import the style " .. file .. ": " .. tostring(err)) end
    end
  end
  ls:close()
  return imported
end
M.styles_imported = M.import_styles()

-- Waits until every sidecar does (want == true) or doesn't contain the touch tag. Returns the
-- images whose sidecar didn't get there within 30 s.
local function wait_sidecars(images, want)
  local late = {}
  for _, img in ipairs(images) do late[#late + 1] = img end
  for _ = 1, 60 do
    local still = {}
    for _, img in ipairs(late) do
      local text = read(img.sidecar) or ""
      if (text:find(TOUCH_TAG, 1, true) ~= nil) ~= want then still[#still + 1] = img end
    end
    late = still
    if #late == 0 then return late end
    dt.control.sleep(500)
  end
  return late
end

-- darktable writes sidecars in the background, and changes made in the darkroom only when it
-- is left: a tag added and removed again proves two fresh writes (journal 2026-11-24/26).
local function refresh_sidecars(images)
  local tag = dt.tags.create(TOUCH_TAG)
  for _, img in ipairs(images) do img:attach_tag(tag) end
  local late1 = wait_sidecars(images, true)
  for _, img in ipairs(images) do img:detach_tag(tag) end
  local late2 = wait_sidecars(images, false)
  local bad = {}
  for _, img in ipairs(late1) do bad[img] = true end
  for _, img in ipairs(late2) do bad[img] = true end
  return bad
end

local META = { "rating", "red", "yellow", "green", "blue", "purple",
  "title", "description", "creator", "publisher", "rights", "notes" }

local function keep_metadata(img)
  local kept = { tags = {} }
  for _, t in ipairs(img:get_tags()) do
    if not has_prefix(t.name, "darktable|") then kept.tags[#kept.tags + 1] = t.name end
  end
  for _, k in ipairs(META) do
    local ok, v = pcall(function() return img[k] end)
    if ok then kept[k] = v end
  end
  return kept
end

local function restore_metadata(img, kept)
  local now = {}
  for _, t in ipairs(img:get_tags()) do now[t.name] = true end
  for _, name in ipairs(kept.tags) do
    if not now[name] then img:attach_tag(dt.tags.create(name)) end
  end
  for _, k in ipairs(META) do
    if kept[k] ~= nil then
      pcall(function() if img[k] ~= kept[k] then img[k] = kept[k] end end)
    end
  end
end

local function apply_plan(text, by_sidecar)
  for line in text:gmatch("[^\n]+") do
    local key, action, arg = line:match("^([^\t]*)\t([^\t]*)\t?(.*)$")
    local img = by_sidecar[key]
    if img and action == "clear" then
      for _, t in ipairs(img:get_tags()) do
        for _, p in ipairs(CLEARED) do
          if has_prefix(t.name, p) then img:detach_tag(t); break end
        end
      end
    elseif img and action == "apply" then
      -- the tool's new edit replaces its earlier one, and with it the earlier fingerprint
      for _, t in ipairs(img:get_tags()) do
        if has_prefix(t.name, EDIT) then img:detach_tag(t) end
      end
      -- darktable reads the whole sidecar, not only its history: what the tool's edit doesn't
      -- carry (tags, rating, colour labels, metadata) would be lost, so it is put back
      local kept = keep_metadata(img)
      img:apply_sidecar(arg)
      restore_metadata(img, kept)
    elseif img and action == "tag" then
      img:attach_tag(dt.tags.create(arg))
    elseif img and action == "untag" then
      for _, t in ipairs(img:get_tags()) do
        if has_prefix(t.name, arg) then img:detach_tag(t) end
      end
    elseif img and action == "duplicate" then
      -- a comparison duplicate (US-10): the tool's edit in the other sky colour
      local xmp, tags = arg:match("^([^\t]*)\t?(.*)$")
      local dup = dt.database.duplicate(img)
      dup:apply_sidecar(xmp)
      for t in tags:gmatch("[^\31]+") do dup:attach_tag(dt.tags.create(t)) end
    elseif img and action == "remove" then
      -- only the tool's own comparison duplicates, unchanged (US-10); never an original
      if img.duplicate_index > 0 then dt.database.delete(img) end
    elseif img and action == "import" then
      -- a stitched panorama (US-13), into the film roll of the set
      local file, tags = arg:match("^([^\t]*)\t?(.*)$")
      M.importing = true
      local ok, new = pcall(dt.database.import, file)
      M.importing = false
      if ok and new then
        for t in tags:gmatch("[^\31]+") do new:attach_tag(dt.tags.create(t)) end
      else
        dt.print("photoflow: cannot import " .. file .. ": " .. tostring(new))
      end
    elseif action == "cleanup" then
      -- only the tool's own work folders for stitching (US-13)
      if arg:match("/stitch/[^/]+$") then dt.control.execute("rm -rf " .. quote(arg)) end
    end
  end
end

-- the night's sky colour (US-10), on any photo of the night
local NIGHT_COLOUR_TAG = "photoflow|night colour|"

--- The photos of the film rolls of `images` that aren't among them but carry a night's sky
--- colour: their night keeps its choice although they aren't handed over.
local function night_colour_lines(images)
  local handed, films, out = {}, {}, {}
  for _, img in ipairs(images) do handed[img.id] = true; films[img.film.id] = img.film end
  for _, film in pairs(films) do
    for i = 1, #film do
      local img = film[i]
      if not handed[img.id] then
        local tags, colour = {}, false
        for _, t in ipairs(img:get_tags()) do
          tags[#tags + 1] = t.name
          if has_prefix(t.name, NIGHT_COLOUR_TAG) then colour = true end
        end
        if colour then
          out[#out + 1] = table.concat({ "night colour", raw_path(img), table.concat(tags, "\31") }, "\t")
        end
      end
    end
  end
  return out
end

-- `wishes`: tags chosen with a panel button (US-14); the tool sets them once the edit has them
--- Ends the running photoflow program and everything it started (US-28).
function M.stop_program()
  if M.running then dt.control.execute("kill -TERM -- -" .. M.running .. " 2>/dev/null") end
end

--- Runs `photoflow <command> <handover> <plan>` with `lines` as the hand-over file and returns
--- the plan it wrote; fails loudly. With `on_progress`, it gets the steps (done, total) the
--- program reports while it runs, and the program is ended once `stopped()` is true; then it
--- returns nil (US-28).
local function call_program(command, lines, on_progress, stopped)
  local handover, plan = os.tmpname(), os.tmpname()
  local f = assert(io.open(handover, "w")); f:write(table.concat(lines, "\n"), "\n"); f:close()
  local config = dt.preferences.read(MODULE, "config", "string")
  local cmd = quote(M.program())
    .. (config ~= "" and (" --config " .. quote(config)) or "")
    .. " " .. command .. " " .. quote(handover) .. " " .. quote(plan)
    .. " 2>>" .. quote(dt.configuration.tmp_dir .. "/photoflow.log")
  local rc
  if on_progress then
    -- US-28: in the background, so darktable's Lua runs on while this waits for the exit code and
    -- reads the progress file the program rewrites after each step. setsid gives the program a
    -- process group of its own, so stopping it also ends its renders.
    local progress, status, pid_file = os.tmpname(), os.tmpname(), os.tmpname()
    os.remove(status)
    dt.control.execute("(PHOTOFLOW_PROGRESS=" .. quote(progress) .. " setsid " .. cmd .. " & echo $! > "
      .. quote(pid_file) .. "; wait $!; echo $? > " .. quote(status .. ".tmp") .. "; mv "
      .. quote(status .. ".tmp") .. " " .. quote(status) .. ") </dev/null >/dev/null 2>&1 &")
    local last, ended = nil, false
    while not rc do
      M.running = (read(pid_file) or ""):match("%d+")
      local p = read(progress)
      if p and p ~= last then
        last = p
        local done, total = p:match("^(%d+)\t(%d+)")
        if done then on_progress(tonumber(done), tonumber(total)) end
      end
      local s = read(status)
      if s then
        rc = tonumber(s:match("%d+")) or -1
      else
        if not ended and M.running and (dt.control.ending or (stopped and stopped())) then
          ended = true
          M.stop_program()
        end
        -- darktable is closing: no waiting for the program's end
        if ended and dt.control.ending then rc = -1 else dt.control.sleep(250) end
      end
    end
    M.running = nil
    os.remove(progress); os.remove(status); os.remove(pid_file)
    if ended then os.remove(handover); os.remove(plan); return nil end
  else
    rc = dt.control.execute(cmd)
  end
  local text = read(plan)
  os.remove(handover); os.remove(plan)
  if rc ~= 0 or not text then
    error("photoflow " .. command .. " failed (exit " .. tostring(rc) .. "), see " ..
      dt.configuration.tmp_dir .. "/photoflow.log")
  end
  return text
end

local function run(images, job, wishes, command, night_colours)
  local by_sidecar = {}
  for _, img in ipairs(images) do by_sidecar[img.sidecar] = img end
  local bad = refresh_sidecars(images)
  if job.valid then job.percent = 0.3 end

  local lines = { "darkroom\t" .. (dt.gui.current_view().id == "darkroom" and "1" or "0") }
  for _, img in ipairs(images) do
    if bad[img] then
      img:attach_tag(dt.tags.create("photoflow|left alone|sidecar not up to date"))
    else
      local tags = {}
      for _, t in ipairs(img:get_tags()) do tags[#tags + 1] = t.name end
      lines[#lines + 1] = table.concat({ "photo", raw_path(img), img.sidecar,
        img.is_altered and "1" or "0", table.concat(tags, "\31"), table.concat(wishes or {}, "\31") }, "\t")
    end
  end
  local photos = #lines - 1
  for _, l in ipairs(night_colours or {}) do lines[#lines + 1] = l end
  -- US-28: the bar moves with the program's steps; the panel names the photo being processed
  local processing = (command or "process") == "process"
  local function on_progress(done, total)
    if job.valid then job.percent = 0.3 + 0.6 * done / math.max(total, 1) end
    if processing and photos > 0 then
      M.progress = "processing photo " .. math.min(done + 1, photos) .. " of " .. photos
    end
  end
  local called, text = pcall(call_program, command or "process", lines, on_progress,
    function() return not job.valid end)
  M.progress = nil
  if not called then error(text, 0) end
  -- stopped in darktable: nothing of the run is applied
  if not text then return end
  if job.valid then job.percent = 0.9 end
  -- the panel's polling pauses meanwhile and a moment after: darktable reloads the collection and
  -- thumbnails after imports and duplicates, and a refresh at the same time can crash it
  M.applying = true
  local ok, err = pcall(apply_plan, text, by_sidecar)
  M.applying = false
  M.quiet_until = os.time() + 2
  if not ok then error(err) end
end

local queue = {}

--- Hands `images` over to photoflow in the background, with the `wishes` of a panel button (tags,
--- optional); runs one after another.
local function enqueue(images, wishes, command)
  if #images == 0 then return end
  local started = {}
  for _, img in ipairs(images) do started[#started + 1] = img.sidecar end
  M.last_started = started
  -- the night colours as they are when the photos are handed over (an answer has just set them)
  local night_colours = night_colour_lines(images)
  M.last_night_colours = {}
  for _, l in ipairs(night_colours) do M.last_night_colours[#M.last_night_colours + 1] = l:match("^[^\t]*\t([^\t]*)") end
  queue[#queue + 1] = { images = images, wishes = wishes, command = command, night_colours = night_colours }
  if M.busy then return end
  M.busy = true
  dt.control.dispatch(function()
    while #queue > 0 do
      local next_run = table.remove(queue, 1)
      local name = next_run.command == "stitch" and "photoflow: panorama stitching"
        or ("photoflow: " .. #next_run.images .. " photos")
      local job = dt.gui.create_job(name, true, function(j) j.valid = false end)
      local ok, err = pcall(run, next_run.images, job, next_run.wishes, next_run.command,
        next_run.night_colours)
      if job.valid then job.valid = false end
      if not ok then M.last_error = tostring(err); dt.print("photoflow: " .. tostring(err)) end
      M.runs = M.runs + 1
    end
    M.busy = false
    if M.refresh then M.refresh() end
  end)
end

function M.process(images, wishes) enqueue(images, wishes, "process") end

--- Stitches the panorama sets among `images` in the background (US-13), with the `wishes` of a
--- panel button.
function M.stitch(images, wishes) enqueue(images, wishes, "stitch") end

-- Panorama sets (US-12): a set is a tag named after its first photo; proposals come from the tool.
local SET = "photoflow|panorama|"
local PROPOSAL = "photoflow|panorama proposal|"
local REJECTED = "photoflow|not a panorama"
local PANO_OPEN = "photoflow|open|panorama sets to confirm"

local function has_tag(img, name)
  for _, t in ipairs(img:get_tags()) do if t.name == name then return true end end
  return false
end

local function detach_prefix(img, prefix)
  for _, t in ipairs(img:get_tags()) do
    if has_prefix(t.name, prefix) then img:detach_tag(t) end
  end
end

local function proposal_of(img)
  for _, t in ipairs(img:get_tags()) do
    if has_prefix(t.name, PROPOSAL) then return t.name end
  end
end

local function first_name(images)
  local first
  for _, img in ipairs(images) do
    local key = (img.exif_datetime_taken or "") .. "\t" .. img.filename
    if not first or key < first.key then first = { key = key, img = img } end
  end
  return first and first.img.filename:gsub("%.[^.]*$", "")
end

local function retire_proposal(img)
  detach_prefix(img, PROPOSAL); detach_prefix(img, PANO_OPEN)
end

--- Marks `images` as one panorama set.
function M.mark_set(images)
  if #images == 0 then return end
  local tag = dt.tags.create(SET .. first_name(images))
  for _, img in ipairs(images) do
    retire_proposal(img); detach_prefix(img, REJECTED); img:attach_tag(tag)
  end
end

local function proposals()
  local groups, names = {}, {}
  for _, img in ipairs(dt.database) do
    local p = proposal_of(img)
    if p then
      if not groups[p] then groups[p] = {}; names[#names + 1] = p end
      table.insert(groups[p], img)
    end
  end
  table.sort(names)
  return groups, names
end

--- Shows the folder of `images` in the lighttable and selects them (darktable selects only photos
--- of the current collection).
function M.show_and_select(images)
  if #images == 0 then return end
  local rule = dt.gui.libs.collect.new_rule()
  rule.mode = "DT_LIB_COLLECT_MODE_AND"; rule.item = "DT_COLLECTION_PROP_FILMROLL"; rule.data = images[1].path
  dt.gui.libs.collect.filter({ rule })
  dt.control.sleep(500)
  dt.gui.selection(images)
end

--- Selects the photos of the proposed set `name` (its tag); returns whether there was one.
function M.select_proposal(name)
  local groups = proposals()
  if not groups[name] then return false end
  M.show_and_select(groups[name])
  return true
end

local last_proposal = nil
--- Selects the photos of the next proposed set; returns its tag, or nil when there is none.
function M.select_next_proposal()
  local _, names = proposals()
  if #names == 0 then return nil end
  local pick = names[1]
  for _, n in ipairs(names) do
    if last_proposal and n > last_proposal then pick = n; break end
  end
  last_proposal = pick
  M.select_proposal(pick)
  return pick
end

--- Confirms the proposal the selected photos come from: the selection becomes the set.
function M.confirm_set(images)
  if #images == 0 then return end
  local p
  for _, img in ipairs(images) do p = p or proposal_of(img) end
  if p then
    local groups = proposals()
    for _, img in ipairs(groups[p] or {}) do retire_proposal(img) end
  end
  M.mark_set(images)
end

--- The photos of the panorama sets of `images`, their panoramas included (US-13).
local function set_members(images)
  local sets = {}
  for _, img in ipairs(images) do
    for _, t in ipairs(img:get_tags()) do
      if has_prefix(t.name, SET) then sets[t.name] = img.film end
    end
  end
  local out = {}
  for name, film in pairs(sets) do
    for i = 1, #film do
      if has_tag(film[i], name) then out[#out + 1] = film[i] end
    end
  end
  return out
end
M.set_members = set_members

--- Confirms the selection as a set, then stitches it (US-13).
function M.confirm_and_stitch(images)
  if #images < 2 then return end
  M.confirm_set(images)
  M.stitch(set_members({ images[1] }))
end

--- Rejects the proposal the selected photos come from: none of its photos is proposed again.
function M.reject_set(images)
  local groups = proposals()
  for _, img in ipairs(images) do
    local p = proposal_of(img)
    for _, other in ipairs(p and groups[p] or { img }) do
      retire_proposal(other); other:attach_tag(dt.tags.create(REJECTED))
    end
  end
end

local function selected()
  local out = {}
  for _, img in ipairs(dt.gui.selection()) do out[#out + 1] = img end
  return out
end

dt.register_event(MODULE .. "_pano_mark", "shortcut", function() M.mark_set(selected()) end,
  "photoflow: mark selection as panorama set")
dt.register_event(MODULE .. "_pano_next", "shortcut", function() M.select_next_proposal() end,
  "photoflow: select next proposed panorama set")
dt.register_event(MODULE .. "_pano_confirm", "shortcut", function() M.confirm_and_stitch(selected()) end,
  "photoflow: confirm and stitch panorama set")
dt.register_event(MODULE .. "_pano_reject", "shortcut", function() M.reject_set(selected()) end,
  "photoflow: not a panorama")


-- The to-do panel (US-14). The folder is the film roll of the photos on screen; while a step is
-- chosen the collection shows only that step's photos, so the panel remembers the folder.
local OPEN = "photoflow|open|"
-- the owner's class (US-26); ANSWER is the earlier answer to "day or night?", replaced by it
local CHOSEN = "photoflow|chosen class|"
local ANSWER = "photoflow|day or night|"
local NIGHT_COLOUR = "photoflow|night colour|"
local MAX_STEPS = 12
M.folder = nil  -- the film roll the panel shows
M.chosen = nil  -- the open step chosen in the panel

local function current_folder()
  local c = dt.collection
  if #c > 0 then return c[1].film end
  return M.folder
end

local function film_images(film)
  local out = {}
  if film then for i = 1, #film do out[#out + 1] = film[i] end end
  return out
end

--- The folder's open steps, sorted by name: { { name =, images = }, … }.
function M.open_steps()
  local by, names = {}, {}
  for _, img in ipairs(film_images(M.folder)) do
    for _, t in ipairs(img:get_tags()) do
      if has_prefix(t.name, OPEN) then
        local n = t.name:sub(#OPEN + 1)
        if not by[n] then by[n] = {}; names[#names + 1] = n end
        table.insert(by[n], img)
      end
    end
  end
  table.sort(names)
  local out = {}
  for _, n in ipairs(names) do out[#out + 1] = { name = n, images = by[n] } end
  return out
end

--- Shows the folder's photos, or only those with one of `tags` (darktable's tag patterns).
local function filter(tags)
  local rules = {}
  local function add(mode, item, data)
    local r = dt.gui.libs.collect.new_rule()
    r.mode = mode; r.item = item; r.data = data
    rules[#rules + 1] = r
  end
  -- darktable joins the rules without parentheses, so AND binds before OR:
  -- film roll AND tag OR film roll AND tag …
  local roll = M.folder.path
  if not tags or #tags == 0 then
    add("DT_LIB_COLLECT_MODE_AND", "DT_COLLECTION_PROP_FILMROLL", roll)
  end
  for i, t in ipairs(tags or {}) do
    add(i == 1 and "DT_LIB_COLLECT_MODE_AND" or "DT_LIB_COLLECT_MODE_OR", "DT_COLLECTION_PROP_FILMROLL", roll)
    add("DT_LIB_COLLECT_MODE_AND", "DT_COLLECTION_PROP_TAG", t)
  end
  dt.gui.libs.collect.filter(rules)
end

-- steps whose photos are shown together with the comparison duplicates (US-10)
local WITH_COMPARISONS = { ["sky colour: neutral or violet?"] = true }

--- Shows only the photos of the open step `name` and selects them; returns them.
function M.choose_step(name)
  M.folder = M.folder or current_folder()
  local images = {}
  for _, s in ipairs(M.open_steps()) do if s.name == name then images = s.images end end
  M.chosen = name
  local tags = { OPEN .. name }
  if WITH_COMPARISONS[name] then tags[2] = "photoflow|comparison|%" end
  filter(tags)
  dt.control.sleep(500)
  dt.gui.selection(images)
  if M.refresh then M.refresh() end
  return images
end

--- The other film rolls with open steps (US-15), oldest first:
--- { { film =, steps = <number of open steps>, photos = <number of photos they list> }, … }.
--- Found from the open-step tags, which know their photos: no walk through the whole library.
function M.other_films()
  local by = {}
  for _, t in ipairs(dt.tags) do
    if has_prefix(t.name, OPEN) then
      for i = 1, #t do
        local img = t[i]
        local film = img.film
        if not (M.folder and film.id == M.folder.id) then
          local e = by[film.id]
          if not e then e = { film = film, steps = {}, photos = {} }; by[film.id] = e end
          e.steps[t.name] = true
          e.photos[img.id] = true
        end
      end
    end
  end
  local out = {}
  for _, e in pairs(by) do
    local ns, np = 0, 0
    for _ in pairs(e.steps) do ns = ns + 1 end
    for _ in pairs(e.photos) do np = np + 1 end
    out[#out + 1] = { film = e.film, steps = ns, photos = np }
  end
  table.sort(out, function(a, b) return a.film.path < b.film.path end)
  return out
end

--- Opens the film roll `film` in the lighttable (US-15).
function M.open_film(film)
  M.folder = film; M.chosen = nil
  filter(nil)
  if M.refresh then M.refresh() end
end

--- Shows the whole folder again.
function M.show_folder()
  M.chosen = nil
  if M.folder then filter(nil) end
  if M.refresh then M.refresh() end
end

local function retag(images, prefix, name)
  for _, img in ipairs(images) do
    detach_prefix(img, prefix)
    img:attach_tag(dt.tags.create(prefix .. name))
  end
end

local function done(images, step)
  for _, img in ipairs(images) do detach_prefix(img, OPEN .. step) end
end

-- the night of a photo, from noon to noon (as the tool's): the date half a day before it was taken
local function night_of(img)
  local y, mo, d, h, mi, se = (img.exif_datetime_taken or ""):match("^(%d+):(%d+):(%d+) (%d+):(%d+):(%d+)")
  if not y then return nil end
  local t = os.time({ year = tonumber(y), month = tonumber(mo), day = tonumber(d), hour = tonumber(h),
    min = tonumber(mi), sec = tonumber(se) })
  return os.date("%Y-%m-%d", t - 12 * 3600)
end

--- The photos darktable shows (the chosen step's) of the nights of `images`, and `images`:
--- the night's colour is chosen for them (US-10), not for photos outside the filter.
local function shown_night_photos(images)
  local nights, out, seen = {}, {}, {}
  for _, img in ipairs(images) do
    local n = night_of(img)
    if n then nights[n] = true end
    out[#out + 1] = img; seen[img.id] = true
  end
  for _, img in ipairs(dt.collection) do
    local n = night_of(img)
    if not seen[img.id] and n and nights[n] then out[#out + 1] = img; seen[img.id] = true end
  end
  return out
end

local function choose_night_colour(images, value)
  if #images == 0 then return end
  local night = shown_night_photos(images)
  retag(night, NIGHT_COLOUR, value)
  M.process(night)
end

local LOOK, DEHAZE = "photoflow|look|", "photoflow|dehaze|"
local SKY_COLOUR, SKY = "photoflow|sky colour|", "photoflow|sky|"
local PANO_LOOK = "photoflow|panorama look|"
local COMPARISON = "photoflow|comparison|"
-- the owner's choices on a photo, forgotten by "process again"
local CHOICES = { LOOK, DEHAZE, SKY_COLOUR, NIGHT_COLOUR, CHOSEN, ANSWER }

local function tag_value(img, prefix)
  for _, t in ipairs(img:get_tags()) do
    if has_prefix(t.name, prefix) then return t.name:sub(#prefix + 1) end
  end
end

--- What the panel knows of a photo's edit, from its tags: { kind =, chosen =, look =, dehaze =,
--- sky = }; kind is the class ("day", "night", "aurora"), "comparison duplicate", "edited by hand",
--- "left alone: <why>", "open step" or "not processed"; chosen is the owner's class (US-26).
function M.photo_state(img)
  local st = {}
  local left, class = tag_value(img, "photoflow|left alone|"), tag_value(img, "photoflow|class|")
  if tag_value(img, COMPARISON) then st.kind = "comparison duplicate"
  elseif left == "edited by hand" then st.kind = "edited by hand"
  elseif left then st.kind = "left alone: " .. left
  elseif class then st.kind = class
  elseif tag_value(img, OPEN) then st.kind = "open step"
  else st.kind = "not processed" end
  st.chosen = tag_value(img, CHOSEN)
  if st.kind == "day" then
    st.look = tag_value(img, LOOK) == "sigmoid" and "sigmoid" or "AgX"
    st.dehaze = (has_tag(img, DEHAZE .. "on") and not has_tag(img, DEHAZE .. "off")) and "dehaze on"
      or "dehaze off"
  elseif st.kind == "aurora" then
    local sky = tag_value(img, SKY)
    st.sky = sky == "blue-violet" and "violet sky" or (sky and "neutral sky" or nil)
  elseif st.kind == "panorama" then
    st.pano = tag_value(img, PANO_LOOK) == "my style" and "my style" or "day look"
    -- another look is stitched from the set's photos (US-13): only while they're there
    -- the looks the set has panoramas in already: each look is stitched once
    local sources = 0
    st.looks = {}
    for _, m in ipairs(M.set_members({ img })) do
      if not has_tag(m, "photoflow|class|panorama") then sources = sources + 1
      else st.looks[tag_value(m, PANO_LOOK) == "my style" and "my style" or "day look"] = true end
    end
    if sources < 2 then st.kind = "panorama, its photos are gone"; st.pano = nil end
  end
  return st
end

-- the buttons that switch the edit of the selected photos: the part of the state they set, its
-- value, and the kind of photo whose edit has it
local SWITCHES = {
  ["AgX"] = { "look", "AgX", "day", LOOK .. "agx" },
  ["sigmoid"] = { "look", "sigmoid", "day", LOOK .. "sigmoid" },
  ["dehaze on"] = { "dehaze", "dehaze on", "day", DEHAZE .. "on" },
  ["dehaze off"] = { "dehaze", "dehaze off", "day", DEHAZE .. "off" },
  ["neutral sky"] = { "sky", "neutral sky", "aurora", SKY_COLOUR .. "neutral" },
  ["violet sky"] = { "sky", "violet sky", "aurora", SKY_COLOUR .. "violet" },
  ["day look"] = { "pano", "day look", "panorama", PANO_LOOK .. "day" },
  ["my style"] = { "pano", "my style", "panorama", PANO_LOOK .. "my style" },
}

-- US-26: the classes the owner can choose
local CLASSES = { "day", "night", "aurora" }

-- the tooltips of the buttons for the selected photos: which photos each one works for (US-26)
M.tooltips = {
  ["day"] = "Sorts the selected photos as day photos",
  ["night"] = "Sorts the selected photos as night photos without aurora",
  ["aurora"] = "Sorts the selected photos as aurora photos",
  ["AgX"] = "Only for day photos: edits them in AgX",
  ["sigmoid"] = "Only for day photos: edits them in sigmoid",
  ["dehaze on"] = "Only for day photos: adds dehaze",
  ["dehaze off"] = "Only for day photos: removes dehaze",
  ["neutral sky"] = "Only for aurora photos: gives them a neutral blue sky",
  ["violet sky"] = "Only for aurora photos: gives them a blue-violet sky",
  ["day look"] = "Only for panoramas: stitches them again in the day look",
  ["my style"] = "Only for panoramas: stitches them again in my style",
  ["mark and stitch"] = "Marks the selected photos as one panorama set and stitches it",
  ["process again"] = "Edits the selected photos from scratch, forgetting their choices",
}

--- For the selected `images`: which buttons can change something (label → true/false), and the
--- line "selected: …" with their state.
function M.selection_state(images)
  local states = {}
  for i, img in ipairs(images) do states[i] = M.photo_state(img) end
  local active = { ["process again"] = #images > 0, ["mark and stitch"] = #images > 1,
    ["Export for print"] = #images > 0 }
  -- US-26: a class button for photos the tool may edit that don't have that class yet
  local FIXED = { ["comparison duplicate"] = true, ["edited by hand"] = true }
  for _, class in ipairs(CLASSES) do
    active[class] = false
    for _, st in ipairs(states) do
      if not FIXED[st.kind] and not has_prefix(st.kind, "panorama") and st.kind ~= class then
        active[class] = true; break
      end
    end
  end
  for label, sw in pairs(SWITCHES) do
    active[label] = false
    for _, st in ipairs(states) do
      if st.kind == sw[3] and st[sw[1]] ~= sw[2] and not (st.looks and st.looks[sw[2]]) then
        active[label] = true; break
      end
    end
  end
  if #images == 0 then return active, "selected: nothing" end
  local parts = {}
  if #images > 1 then parts[1] = #images .. " photos" end
  for _, key in ipairs({ "kind", "look", "dehaze", "sky", "pano" }) do
    local count, order = {}, {}
    for _, st in ipairs(states) do
      local v = st[key]
      if key == "kind" and st.chosen == v then v = v .. " (chosen)" end
      if v then
        if not count[v] then count[v] = 0; order[#order + 1] = v end
        count[v] = count[v] + 1
      end
    end
    if #order == 1 and count[order[1]] == #images then
      parts[#parts + 1] = order[1]
    elseif #order > 0 then
      local each = {}
      for _, v in ipairs(order) do each[#each + 1] = v .. " " .. count[v] end
      parts[#parts + 1] = table.concat(each, ", ")
    end
  end
  return active, "selected: " .. table.concat(parts, " · ")
end

-- a switch button: the tool edits the photos with the switch and sets its tag once the edit has it
local function switch(label)
  local sw = SWITCHES[label]
  if sw[3] == "panorama" then
    -- the panorama's look: stitched again from its set (US-13)
    return function(images)
      local panoramas = {}
      for _, img in ipairs(images) do
        if M.photo_state(img).kind == "panorama" then panoramas[#panoramas + 1] = img end
      end
      M.stitch(M.set_members(panoramas), { sw[4] })
    end
  end
  return function(images) M.process(images, { sw[4] }) end
end

-- Export for print (US-16): each photo with the print preset its edit needs, and a warning when
-- a manual export sharpens an edit twice. From the US-16 spike (journal 2026-11-28): a preset is
-- loaded with an action, and darktable reads the style when the export job runs, so one group is
-- exported to the end before the next preset is loaded; every exported photo raises
-- "intermediate-export-image" (Lua's own write_image too, without a storage), and nothing tells
-- when an export has finished.
local PRINT_STYLE = "photoflow Druck v1" -- the style of "Fotobuch (neu)"
local OLD_PRESET, NEW_PRESET = "Fotobuch", "Fotobuch (neu)"
local function export_style()
  return dt.preferences.read("darktable", "plugins/lighttable/export/style", "string")
end

M.exporting = false -- the button exports: its photos aren't checked
M.export_seen = {} -- the photos darktable wrote for the button's current group
M.last_export = {} -- the button's last export: "<raw>\t<preset>\t<style>\t<file>" per photo
M.export_runs = 0
M.export_checks = 0 -- manual exports checked
M.warnings = 0
M.last_warning = nil

--- The print preset of each of `images` (image → name), from the sidecars darktable has just
--- written; fails loudly rather than guess.
local function presets_of(images)
  local bad = refresh_sidecars(images)
  local by_sidecar, lines = {}, {}
  for _, img in ipairs(images) do
    if bad[img] then error(img.filename .. ": darktable didn't write its sidecar, its sharpening is unknown") end
    by_sidecar[img.sidecar] = img
    lines[#lines + 1] = img.sidecar
  end
  local out = {}
  for line in call_program("export-presets", lines):gmatch("[^\n]+") do
    local sidecar, preset = line:match("^(.*)\t(.*)$")
    if sidecar and by_sidecar[sidecar] then out[by_sidecar[sidecar]] = preset end
  end
  for _, img in ipairs(images) do
    if not out[img] then error(img.filename .. ": photoflow chose no export preset") end
  end
  return out
end

-- loads an export preset; its style proves it is there: only "Fotobuch (neu)" has the print style
local function load_preset(preset)
  dt.gui.action("lib/export/preset/" .. preset, 0, "", "activate", 1.0)
  dt.control.sleep(500)
  if (export_style() == PRINT_STYLE) ~= (preset == NEW_PRESET) then
    error("the export preset \"" .. preset .. "\" is missing or has another style (now: \"" ..
      export_style() .. "\"), see photoflow's darktable setup")
  end
end

-- the photos of the group being exported: the lighttable shows only them
local EXPORTING = "photoflow|exporting"

-- With "prioritize the hovered image" darktable exports the photo under the mouse instead of the
-- selection, unless that photo is selected too: the lighttable shows only the group, all selected,
-- so whatever the mouse is over belongs to it.
local function show_only(group)
  local tag = dt.tags.create(EXPORTING)
  for _, img in ipairs(group) do img:attach_tag(tag) end
  local rule = dt.gui.libs.collect.new_rule()
  rule.mode = "DT_LIB_COLLECT_MODE_AND"; rule.item = "DT_COLLECTION_PROP_TAG"; rule.data = EXPORTING
  dt.gui.libs.collect.filter({ rule })
  dt.control.sleep(1000)
  dt.gui.selection(group)
  dt.control.sleep(500)
end

local function untag_exporting(images)
  local tag = dt.tags.create(EXPORTING)
  for _, img in ipairs(images) do
    if has_tag(img, EXPORTING) then img:detach_tag(tag) end
  end
end

local function export_group(preset, group, job, done, total)
  local wanted = {}
  for _, img in ipairs(group) do wanted[img.id] = true end
  load_preset(preset)
  show_only(group)
  -- a safety net: the export starts only once darktable acts on exactly the group
  local waited = os.time()
  local told = false
  while true do
    local acts = dt.gui.action_images
    local same = #acts == #group
    for _, img in ipairs(acts) do if not wanted[img.id] then same = false end end
    if same then break end
    if not told then
      dt.print("photoflow: export for print waits: move the mouse off the photos")
      told = true
    end
    if os.time() - waited > 600 then
      error("darktable didn't act on the photos to export for 10 minutes (the mouse over a photo?)")
    end
    dt.control.sleep(500)
  end
  M.export_seen = {}
  dt.gui.action("lib/export/start export", 0, "", "activate", 1.0)
  local count, since = 0, os.time()
  while count < #group do
    dt.control.sleep(500)
    for i = count + 1, #M.export_seen do
      local e = M.export_seen[i]
      if not wanted[e.image.id] then
        error("darktable exported " .. e.image.filename .. ", which wasn't selected (was the mouse over a photo?); stopped")
      end
      M.last_export[#M.last_export + 1] = table.concat({ raw_path(e.image), preset, e.style, e.file }, "\t")
    end
    if #M.export_seen > count then
      count = #M.export_seen; since = os.time()
      if job.valid then job.percent = (done + count) / total end
    elseif os.time() - since > 600 then
      error("darktable exported " .. count .. " of " .. #group .. " photos with \"" .. preset ..
        "\", then nothing for 10 minutes")
    end
  end
end

--- Exports `images` for print in the background: those whose edit sharpens with "Fotobuch", the
--- others with "Fotobuch (neu)", each preset as saved; the export module ends on "Fotobuch (neu)".
function M.export_for_print(images)
  if #images == 0 or M.exporting then return end
  M.exporting = true
  dt.control.dispatch(function()
    local job = dt.gui.create_job("photoflow: export for print, " .. #images .. " photos", true,
      function(j) j.valid = false end)
    -- what the lighttable showed, restored afterwards
    local collection = dt.gui.libs.collect.filter()
    local ok, err = pcall(function()
      local presets = presets_of(images)
      M.last_export = {}
      local done = 0
      for _, preset in ipairs({ OLD_PRESET, NEW_PRESET }) do
        local group = {}
        for _, img in ipairs(images) do
          if presets[img] == preset then group[#group + 1] = img end
        end
        if #group > 0 then
          export_group(preset, group, job, done, #images)
          untag_exporting(group)
          done = done + #group
        end
      end
      load_preset(NEW_PRESET)
    end)
    if job.valid then job.valid = false end
    untag_exporting(images)
    dt.gui.libs.collect.filter(collection)
    dt.control.sleep(1000)
    dt.gui.selection(images)
    M.exporting = false
    M.export_runs = M.export_runs + 1
    if ok then
      dt.print("photoflow: exported " .. #images .. (#images == 1 and " photo" or " photos") .. " for print")
    else
      M.last_error = tostring(err)
      dt.print("photoflow: " .. tostring(err))
    end
  end)
end

local function names(list)
  local shown = {}
  for i = 1, math.min(#list, 8) do shown[i] = list[i] end
  return table.concat(shown, ", ") .. (#list > 8 and (" and " .. (#list - 8) .. " more") or "")
end

-- Warnings stay in the panel until the owner presses "OK", also across a restart of darktable
-- (a message of darktable's own disappears after a few seconds).
function M.warning() return dt.preferences.read(MODULE, "warning", "string") end

function M.add_warning(msg)
  local before = M.warning()
  dt.preferences.write(MODULE, "warning", "string", before == "" and msg or (before .. "\n\n" .. msg))
  dt.print("photoflow: " .. msg)
  if M.refresh then M.refresh() end
end

function M.dismiss_warning()
  dt.preferences.write(MODULE, "warning", "string", "")
  if M.refresh then M.refresh() end
end

-- breaks `text` into lines of at most `width` characters, at spaces
local function wrap(text, width)
  local out = {}
  for para in (text .. "\n"):gmatch("(.-)\n") do
    local line = ""
    for word in para:gmatch("%S+") do
      if line ~= "" and utf8.len(line) + 1 + utf8.len(word) > width then
        out[#out + 1] = line; line = word
      else
        line = line == "" and word or (line .. " " .. word)
      end
    end
    out[#out + 1] = line
  end
  return table.concat(out, "\n")
end

-- A manual export with the print style: once it has as many photos as darktable acted on when
-- the first was written (or two minutes after the last), the photos whose edit already sharpens
-- are named in one message.
local manual = nil
local function check_manual_export()
  while manual and #manual.images < manual.expected and os.time() - manual.last < 120 do
    dt.control.sleep(1000)
  end
  local m = manual
  manual = nil
  local ok, err = pcall(function()
    local presets = presets_of(m.images)
    local twice = {}
    for i, img in ipairs(m.images) do
      if presets[img] == OLD_PRESET then twice[#twice + 1] = m.files[i]:match("[^/]*$") end
    end
    if #twice == 0 then return end
    local msg = #twice .. (#twice == 1 and " photo already sharpens" or " photos already sharpen")
      .. " and " .. (#twice == 1 and "was" or "were") .. " exported with \"" .. PRINT_STYLE
      .. "\", sharpened twice: " .. names(twice) .. ". Export "
      .. (#twice == 1 and "it" or "them") .. " again with \"Export for print\"."
    M.warnings = M.warnings + 1
    M.last_warning = msg
    M.add_warning(msg)
  end)
  if not ok then M.last_error = tostring(err); dt.print("photoflow: " .. tostring(err)) end
  M.export_checks = M.export_checks + 1
end

dt.register_event(MODULE .. "_export", "intermediate-export-image", function(_, image, filename, _, storage)
  if not storage then return end
  if M.exporting then
    M.export_seen[#M.export_seen + 1] = { image = image, style = export_style(), file = filename }
    return
  end
  if export_style() ~= PRINT_STYLE then return end
  if not manual then
    manual = { expected = #dt.gui.action_images, images = {}, files = {}, last = os.time() }
    dt.control.dispatch(check_manual_export)
  end
  manual.images[#manual.images + 1] = image
  manual.files[#manual.files + 1] = filename
  manual.last = os.time()
end)

-- US-26: the owner's class replaces an earlier one and the earlier answer to "day or night?"
local function choose_class(images, class)
  for _, img in ipairs(images) do detach_prefix(img, ANSWER) end
  retag(images, CHOSEN, class)
  M.process(images)
end

--- The panel's buttons, by label: each acts on the selected photos.
M.buttons = {
  ["done"] = function(images) if M.chosen then done(images, M.chosen) end end,
  ["day"] = function(images) choose_class(images, "day") end,
  ["night"] = function(images) choose_class(images, "night") end,
  ["aurora"] = function(images) choose_class(images, "aurora") end,
  ["neutral"] = function(images) choose_night_colour(images, "neutral") end,
  ["violet"] = function(images) choose_night_colour(images, "violet") end,
  ["next set"] = function() M.select_next_proposal() end,
  ["confirm and stitch"] = function(images) M.confirm_and_stitch(images) end,
  ["not a panorama"] = function(images) M.reject_set(images) end,
  ["mark and stitch"] = function(images)
    if #images < 2 then return end
    M.mark_set(images); M.stitch(M.set_members({ images[1] }))
  end,
  ["AgX"] = switch("AgX"),
  ["sigmoid"] = switch("sigmoid"),
  ["dehaze on"] = switch("dehaze on"),
  ["dehaze off"] = switch("dehaze off"),
  ["neutral sky"] = switch("neutral sky"),
  ["violet sky"] = switch("violet sky"),
  ["day look"] = switch("day look"),
  ["my style"] = switch("my style"),
  -- from the start: the photo's choices are forgotten (not those of other photos)
  ["process again"] = function(images)
    for _, img in ipairs(images) do
      for _, p in ipairs(CHOICES) do detach_prefix(img, p) end
    end
    M.process(images)
  end,
  ["Export for print"] = function(images) M.export_for_print(images) end,
  ["leave this film roll out"] = function() M.leave_out(true) end,
  ["take this film roll back in"] = function() M.leave_out(false) end,
}

-- which button groups a step shows besides the ones for any selection
local STEP_GROUPS = {
  ["choose a photo classification"] = "answer",
  -- the question's name before US-26, on photos not processed since
  ["day or night?"] = "answer",
  ["sky colour: neutral or violet?"] = "colour",
  ["panorama sets to confirm"] = "panorama",
}

local function selected_images()
  local out = {}
  for _, img in ipairs(dt.gui.selection()) do out[#out + 1] = img end
  return out
end

--- Presses the button `label` for the selected photos.
function M.press(label)
  local f = M.buttons[label]
  if not f then error("no button " .. label) end
  f(selected_images())
  if M.refresh then M.refresh() end
end

-- tags the tool gives every photo it processed: a class, an open step or a report
local PROCESSED = { "photoflow|class|", OPEN, "photoflow|left alone|" }

local function processed(img)
  for _, t in ipairs(img:get_tags()) do
    for _, p in ipairs(PROCESSED) do if has_prefix(t.name, p) then return true end end
  end
  return false
end

-- US-25: photos the owner doesn't use the tool on: tagged so, or taken before the date
-- `leave_out_before` in photoflow's configuration file
local LEFT_OUT = "photoflow|left out"

local function config_path()
  local p = dt.preferences.read(MODULE, "config", "string")
  if p ~= "" then return (p:gsub("^~", os.getenv("HOME") or "~")) end
  local base = os.getenv("XDG_CONFIG_HOME")
  if not base or base == "" then base = (os.getenv("HOME") or "") .. "/.config" end
  return base .. "/photoflow/config.toml"
end

--- The cut-off date as "YYYY:MM:DD" (darktable's EXIF date format), or nil.
function M.leave_out_before()
  local text = read(config_path()) or ""
  for line in text:gmatch("[^\n]+") do
    if line:match("^%s*%[") then break end -- only top-level keys
    local y, m, d = line:match('^%s*leave_out_before%s*=%s*"(%d%d%d%d)%-(%d%d)%-(%d%d)"')
    if y then return y .. ":" .. m .. ":" .. d end
  end
  return nil
end

local function taken(img)
  local d = img.exif_datetime_taken or ""
  return d:match("^%d%d%d%d:%d%d:%d%d") and d:sub(1, 10) or nil
end

--- The folder's photos: how many there are, processed, left out (and not processed), and
--- neither. Photos without a capture date (stitched panoramas) count as taken at the folder's
--- latest capture date.
function M.counts()
  local images = film_images(M.folder)
  local cutoff = M.leave_out_before()
  local latest = nil
  for _, img in ipairs(images) do
    local d = taken(img)
    if d and (not latest or d > latest) then latest = d end
  end
  local c = { photos = #images, processed = 0, left_out = 0, unprocessed = 0 }
  for _, img in ipairs(images) do
    if processed(img) then
      c.processed = c.processed + 1
    else
      local d = taken(img) or latest
      if has_tag(img, LEFT_OUT) or (cutoff and d and d < cutoff) then
        c.left_out = c.left_out + 1
      else
        c.unprocessed = c.unprocessed + 1
      end
    end
  end
  return c
end

--- "open", "done", "not processed" or "left out" (no photo processed, none left to process).
function M.state(steps, c)
  if #steps > 0 then return "open" end
  if c.processed > 0 then return "done" end
  if c.photos > 0 and c.unprocessed == 0 then return "left out" end
  return "not processed"
end

--- Tags every photo of the folder "left out", or takes the tag away again.
function M.leave_out(on)
  for _, img in ipairs(film_images(M.folder)) do
    if on then img:attach_tag(dt.tags.create(LEFT_OUT)) else detach_prefix(img, LEFT_OUT) end
  end
  if M.refresh then M.refresh() end
end

--- What the panel shows: "not processed", "left out", or "done" or one line per step
--- "<name>\t<count>", followed by "unprocessed\t<count>" when some photos aren't processed.
function M.summary()
  local steps, c = M.open_steps(), M.counts()
  local state = M.state(steps, c)
  if state == "not processed" or state == "left out" then return state end
  local lines = {}
  if state == "done" then lines[1] = "done" end
  for _, s in ipairs(steps) do lines[#lines + 1] = s.name .. "\t" .. #s.images end
  if c.unprocessed > 0 then lines[#lines + 1] = "unprocessed\t" .. c.unprocessed end
  return table.concat(lines, "\n")
end

local function install_panel()
  local nw = dt.new_widget
  local header = nw("label") { label = "", halign = "start", ellipsize = "middle" }
  local step_buttons = {}
  for i = 1, MAX_STEPS do
    step_buttons[i] = nw("button") { label = "", visible = false,
      clicked_callback = function(self) M.choose_step(self.tooltip) end }
  end
  local whole = nw("button") { label = "show whole folder", clicked_callback = function() M.show_folder() end }
  local leave_out = nw("button") { label = "leave this film roll out", visible = false,
    tooltip = "I don't use photoflow on these photos (tags them \"photoflow|left out\")",
    clicked_callback = function() M.leave_out(true) end }
  local take_back = nw("button") { label = "take this film roll back in", visible = false,
    clicked_callback = function() M.leave_out(false) end }
  local by_label = {}
  -- the rows of buttons for the selected photos: { caption =, labels = } (US-26)
  M.rows = {}
  -- a row of buttons, after a `caption` if there is one
  local function row(labels, caption)
    local box = nw("box") { orientation = "horizontal" }
    if caption then box[1] = nw("label") { label = caption, halign = "start" } end
    for _, l in ipairs(labels) do
      by_label[l] = nw("button") { label = l, tooltip = M.tooltips[l],
        clicked_callback = function() M.press(l) end }
      box[#box + 1] = by_label[l]
    end
    return box
  end
  local function selected_row(labels, caption)
    M.rows[#M.rows + 1] = { caption = caption or "", labels = labels }
    return row(labels, caption)
  end
  local selected_line = nw("label") { label = "", halign = "start", ellipsize = "end" }
  -- US-28: "processing photo X of N" while photoflow runs
  local progress_line = nw("label") { label = "", halign = "start", visible = false }
  local groups = {
    -- answered with the class buttons of the selected photos (US-26)
    answer = nw("box") { orientation = "horizontal",
      nw("label") { label = "answer with a class button below", halign = "start" } },
    colour = row({ "neutral", "violet" }, "this night:"),
    panorama = row({ "next set", "confirm and stitch", "not a panorama" }),
    done = row({ "done" }),
  }
  local steps_box = nw("box") { orientation = "vertical", table.unpack(step_buttons) }
  local MAX_FILMS = 15
  local film_of = {}
  local film_buttons = {}
  for i = 1, MAX_FILMS do
    film_buttons[i] = nw("button") { label = "", visible = false,
      clicked_callback = function() if film_of[i] then M.open_film(film_of[i]) end end }
  end
  local more = nw("label") { label = "", halign = "start", visible = false }
  local films_box = nw("box") { orientation = "vertical", table.unpack(film_buttons) }
  local export = row({ "Export for print" })
  by_label["Export for print"].tooltip = 'Exports the selected photos using the "Fotobuch" or "Fotobuch (neu)" presets'
  -- its name lets the CSS rule photoflow setup puts into darktable's user.css colour it
  local warning = nw("label") { label = "", halign = "start", visible = false,
    name = "photoflow-warning" }
  local warning_ok = nw("button") { label = "OK", visible = false,
    tooltip = "The warning above has been read: remove it",
    clicked_callback = function() M.dismiss_warning() end }
  local panel = nw("box") {
    orientation = "vertical",
    warning,
    warning_ok,
    header,
    progress_line,
    steps_box,
    whole,
    leave_out,
    take_back,
    nw("section_label") { label = "chosen step" },
    groups.answer, groups.colour, groups.panorama, groups.done,
    nw("section_label") { label = "selected photos" },
    selected_line,
    selected_row({ "day", "night", "aurora" }, "class:"),
    selected_row({ "AgX", "sigmoid" }, "day photos:"),
    selected_row({ "dehaze on", "dehaze off" }, "day photos:"),
    selected_row({ "neutral sky", "violet sky" }, "aurora photos:"),
    selected_row({ "day look", "my style" }, "panoramas:"),
    selected_row({ "mark and stitch", "process again" }),
    nw("section_label") { label = "other film rolls with open steps" },
    films_box,
    more,
    nw("section_label") { label = "export" },
    export,
  }

  function M.refresh()
    if not M.chosen then M.folder = current_folder() end
    local steps = M.open_steps()
    -- a step I've answered for all its photos: back to the whole folder
    if M.chosen then
      local open = false
      for _, s in ipairs(steps) do if s.name == M.chosen then open = true end end
      if not open then M.chosen = nil; filter(nil) end
    end
    local folder = M.folder and M.folder.path:match("[^/]*$") or "no folder"
    local c = M.counts()
    local st = M.state(steps, c)
    local state = ({ open = "open steps", done = "done, nothing open",
      ["not processed"] = "not processed yet", ["left out"] = "left out" })[st]
    if st ~= "not processed" and c.unprocessed > 0 then
      state = state .. " (" .. c.unprocessed .. (c.unprocessed == 1 and " photo" or " photos") .. " not processed)"
    end
    leave_out.visible = st == "not processed"
    take_back.visible = false
    for _, img in ipairs(film_images(M.folder)) do
      if has_tag(img, LEFT_OUT) then take_back.visible = true; break end
    end
    local w = M.warning()
    warning.visible = w ~= ""
    warning_ok.visible = w ~= ""
    warning.label = w ~= "" and ("⚠ " .. wrap(w, 44)) or ""
    header.label = folder .. ": " .. state
    progress_line.visible = M.progress ~= nil
    progress_line.label = M.progress or ""
    for i, b in ipairs(step_buttons) do
      local s = steps[i]
      b.visible = s ~= nil
      if s then
        b.tooltip = s.name
        b.label = (s.name == M.chosen and "▸ " or "") .. s.name .. " (" .. #s.images .. ")"
      end
    end
    whole.visible = M.chosen ~= nil
    local g = M.chosen and (STEP_GROUPS[M.chosen] or "done")
    for name, box in pairs(groups) do box.visible = (name == g) end

    local active, line = M.selection_state(selected_images())
    for label, b in pairs(by_label) do
      if active[label] ~= nil then b.sensitive = active[label] end
    end
    selected_line.label = line
    selected_line.tooltip = line
    M.shown = { active = active, line = line }

    local others = M.other_films()
    for i, b in ipairs(film_buttons) do
      local o = others[i]
      film_of[i] = o and o.film
      b.visible = o ~= nil
      if o then
        b.label = o.film.path:match("[^/]*$") .. " — " .. o.steps .. (o.steps == 1 and " step, " or " steps, ")
          .. o.photos .. (o.photos == 1 and " photo" or " photos")
      end
    end
    more.visible = #others > MAX_FILMS
    more.label = #others == 0 and "" or ("… and " .. (#others - MAX_FILMS) .. " more")
  end

  dt.register_lib(MODULE .. "_todo", "photoflow: to do", true, false,
    { [dt.gui.views.lighttable] = { "DT_UI_CONTAINER_PANEL_RIGHT_CENTER", 100 } }, panel, nil, nil)
  M.refresh()
end

if dt.gui.current_view().id == "lighttable" then
  install_panel()
else
  local installed = false
  dt.register_event(MODULE .. "_todo", "view-changed", function(_, _, new_view)
    if new_view.id == "lighttable" and not installed then installed = true; install_panel() end
  end)
end
dt.register_event(MODULE .. "_todo_view", "view-changed", function()
  if M.refresh then M.refresh() end
end)
-- darktable has no Lua event for a changed selection or collection: the panel looks three times a
-- second whether the selected photos (and, for a few, their tags) or the photos on screen changed
local WATCHED_TAGS = 20
local function on_screen()
  local sel, key = dt.gui.selection(), {}
  for _, img in ipairs(sel) do
    key[#key + 1] = img.id
    if #sel <= WATCHED_TAGS then key[#key + 1] = #img:get_tags() end
  end
  local c = dt.collection
  key[#key + 1] = "|" .. #c .. "|" .. (#c > 0 and c[1].id or "")
  -- and whether photoflow's progress changed (US-28)
  key[#key + 1] = "|" .. (M.progress or "")
  return table.concat(key, ",")
end
M.watching = true
dt.control.dispatch(function()
  local last
  -- not while darktable shows its window for the first time: a refresh then crashed it (US-16)
  dt.control.sleep(5000)
  while M.watching and not dt.control.ending do
    dt.control.sleep(333)
    if M.refresh and not M.applying and os.time() >= (M.quiet_until or 0)
        and dt.gui.current_view().id == "lighttable" then
      local ok, key = pcall(on_screen)
      if ok and key ~= last then
        last = key
        local done, err = pcall(M.refresh)
        if not done then M.last_error = tostring(err) end
      end
    end
  end
end)

local imported = {}
dt.register_event(MODULE, "post-import-image", function(_, img)
  -- not the tool's own panoramas (US-13)
  if M.importing then return end
  if dt.preferences.read(MODULE, "after_import", "bool") then imported[#imported + 1] = img end
end)
dt.register_event(MODULE, "post-import-film", function()
  local images = imported; imported = {}
  M.process(images)
end)
-- US-28: closing darktable ends a running photoflow program too
dt.register_event(MODULE .. "_exit", "exit", function() M.stop_program() end)

dt.register_event(MODULE, "shortcut", function()
  local images = {}
  for _, img in ipairs(dt.gui.action_images) do images[#images + 1] = img end
  M.process(images)
end, "photoflow: process photos")
