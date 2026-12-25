-- find_entities: filtered entity search in an area, batch areas, or whole surface
local surface = MCP.surface(args)
local viewer_force = MCP.force(args)
local fair = args._fair_play == true
local filter = {}
local area = MCP.area(args, nil)
local batch_areas = nil
if type(args.areas) == "table" and #args.areas > 0 then
  if #args.areas > 32 then
    MCP.err("maximum 32 areas per find_entities call")
  end
  batch_areas = {}
  for ai = 1, #args.areas do
    local a = args.areas[ai]
    local resolved = nil
    if type(a) == "table" then
      if a.left_top and a.right_bottom then
        resolved = { left_top = a.left_top, right_bottom = a.right_bottom }
      elseif a.position or (a.x and a.y) then
        resolved = MCP.area(a, a.radius or 8)
      elseif type(a[1]) == "table" and type(a[2]) == "table" then
        resolved = { left_top = a[1], right_bottom = a[2] }
      elseif type(a[1]) == "number" and type(a[2]) == "number" and type(a[3]) == "number" and type(a[4]) == "number" then
        resolved = { left_top = { x = a[1], y = a[2] }, right_bottom = { x = a[3], y = a[4] } }
      end
    end
    if not resolved then
      MCP.err("areas[" .. tostring(ai) .. "] must be {left_top, right_bottom}, {position, radius}, or [x1, y1, x2, y2]")
    end
    batch_areas[#batch_areas + 1] = resolved
  end
elseif area then
  filter.area = area
end
local has_name = args.name ~= nil and args.name ~= ""
local has_type = args.type ~= nil and args.type ~= ""
local has_ghost = args.ghost_name ~= nil and args.ghost_name ~= ""
if has_name then
  if type(args.name) == "string" and not prototypes.entity[args.name] and not has_type then
    -- Agents frequently pass entity type (e.g. name="tree" or "furnace") instead of prototype name
    filter.type = args.name
  else
    filter.name = args.name
  end
end
if has_type then filter.type = args.type end

local query_enemy = false
local query_neutral = false
if args.force ~= nil and args.force ~= "" then
  local function resolve_one(fname)
    if type(fname) ~= "string" or fname == "" then return nil end
    local f = game.forces[fname]
    if not f then MCP.err("unknown force: " .. fname) end
    if fair then
      -- Fair-play: allow own force, neutral, and hostile enemy forces (still gated by MCP.can_see fog-of-war/visibility).
      -- Never allow spying on unrelated non-hostile player forces.
      if f == viewer_force or f.name == "enemy" or f.name == "neutral" or viewer_force.is_enemy(f) then
        if f.name == "enemy" or viewer_force.is_enemy(f) then query_enemy = true end
        if f.name == "neutral" then query_neutral = true end
        return f
      end
      return viewer_force
    end
    if f.name == "enemy" or viewer_force.is_enemy(f) then query_enemy = true end
    if f.name == "neutral" then query_neutral = true end
    return f
  end
  if type(args.force) == "table" then
    local flist = {}
    for _, fn in ipairs(args.force) do
      local rf = resolve_one(fn)
      if rf then flist[#flist + 1] = rf end
    end
    if #flist > 0 then filter.force = flist end
  else
    filter.force = resolve_one(args.force)
  end
end

if has_ghost then filter.ghost_name = args.ghost_name end
if args.exclude_resources ~= false and not has_type and not has_name and not has_ghost then
  -- build a positive type list instead of filter.invert = true (invert negates
  -- force AND type together, which would return neutral trees/ores/enemies!)
  local exclude = {
    resource = true, tree = true, ["simple-entity"] = true, fish = true, cliff = true,
    ["character-corpse"] = true, corpse = true, ["item-entity"] = true, ["highlight-box"] = true,
    ["smoke-with-trigger"] = true, fire = true, ["particle-source"] = true,
    ["deconstructible-tile-proxy"] = true, ["entity-ghost"] = true, ["tile-ghost"] = true,
    ["item-request-proxy"] = true, sticker = true, projectile = true, stream = true, beam = true,
    ["flying-text"] = true, ["speech-bubble"] = true, explosion = true, arrow = true,
    ["artillery-flare"] = true, ["rail-remnants"] = true, lightning = true,
    asteroid = true, ["asteroid-chunk"] = true, plant = true, segment = true,
    ["temporary-container"] = true,
  }
  if args.include_obstacles or query_neutral then
    exclude.tree = nil
    exclude["simple-entity"] = nil
    exclude.cliff = nil
  end
  if not (args.include_enemies or query_enemy) then
    exclude.unit = true
    exclude["unit-spawner"] = true
    exclude.turret = true
    exclude["spider-unit"] = true
    exclude["segmented-unit"] = true
  end
  local seen_t, types = {}, {}
  for _, p in pairs(prototypes.entity) do
    local t = p.type
    if not seen_t[t] and not exclude[t] then
      seen_t[t] = true
      types[#types + 1] = t
    end
  end
  filter.type = types
end
local force = viewer_force
if args._stream_fx and area then
  local lt, rb = area.left_top or area[1], area.right_bottom or area[2]
  local w = math.abs((rb.x or rb[1]) - (lt.x or lt[1]))
  local h = math.abs((rb.y or rb[2]) - (lt.y or lt[2]))
  if w <= 36 and h <= 36 then
    MCP.fx_area(surface, force, area, "[AI] 实体检索", { r = 0.35, g = 0.85, b = 1.0, a = 0.65 }, 72)
  end
end
local limit = math.max(1, math.min(2000, math.floor(tonumber(args.limit) or 200)))
local offset = math.max(0, math.floor(tonumber(args.offset) or 0))
local need_end = offset + limit
local COUNT_CAP = 10000
local visible_ents
local total_visible = nil
local areas_scanned = nil
local per_area_counts = nil

-- Fast chunk-cached visibility check for fair-play mode
local charted_chunk_cache = {}
local function can_see_fast(e)
  if not fair then return true end
  local f = e.force
  if f == force then
    local p = e.position
    local ck = math.floor(p.x / 32) .. "," .. math.floor(p.y / 32)
    local cv = charted_chunk_cache[ck]
    if cv == nil then
      cv = MCP.is_charted(surface, force, p.x, p.y)
      charted_chunk_cache[ck] = cv
    end
    return cv
  end
  return MCP.can_see(surface, force, e)
end

if batch_areas then
  visible_ents = {}
  per_area_counts = {}
  areas_scanned = 0
  local seen_uid, seen_anon = {}, {}
  local matched_total = 0
  local hit_count_cap = false
  for ai = 1, #batch_areas do
    areas_scanned = ai
    filter.area = batch_areas[ai]
    filter.limit = nil
    local chunk_ents = surface.find_entities_filtered(filter)
    local area_cnt = 0
    for ei = 1, #chunk_ents do
      local e = chunk_ents[ei]
      if can_see_fast(e) then
        local uid = e.unit_number
        local dup = false
        if uid then
          if seen_uid[uid] then dup = true else seen_uid[uid] = true end
        else
          local ep = e.position
          local ak = e.name .. "@" .. tostring(MCP.round(ep.x, 2)) .. "," .. tostring(MCP.round(ep.y, 2))
          if seen_anon[ak] then dup = true else seen_anon[ak] = true end
        end
        if not dup then
          area_cnt = area_cnt + 1
          matched_total = matched_total + 1
          if matched_total > offset and #visible_ents < limit then
            visible_ents[#visible_ents + 1] = e
          end
          if matched_total >= COUNT_CAP and args.count_total ~= true then
            hit_count_cap = true
            break
          end
        end
      end
    end
    per_area_counts[ai] = area_cnt
    if hit_count_cap then break end
  end
  if not hit_count_cap then
    total_visible = matched_total
  end
else
  if not fair and area == nil and args.count_total ~= true then
    -- fetch need_end+1 so we know if truncated without always doing a full-surface count
    filter.limit = need_end + 1
  end
  local ents = surface.find_entities_filtered(filter)
  visible_ents = {}
  local matched_total = 0
  local hit_count_cap = false
  if fair then
    local exact_scan_ok = (area ~= nil) or (args.count_total == true) or (#ents <= 20000)
    for i = 1, #ents do
      local e = ents[i]
      if can_see_fast(e) then
        matched_total = matched_total + 1
        if matched_total > offset and #visible_ents < limit then
          visible_ents[#visible_ents + 1] = e
        end
        if not exact_scan_ok and matched_total > need_end then
          hit_count_cap = true
          break
        end
      end
    end
    if not hit_count_cap then
      total_visible = matched_total
    end
  else
    matched_total = #ents
    for i = offset + 1, math.min(#ents, need_end) do
      visible_ents[#visible_ents + 1] = ents[i]
    end
    if area ~= nil or args.count_total == true then
      if filter.limit ~= nil and #ents > need_end then
        filter.limit = nil
        total_visible = surface.count_entities_filtered(filter)
      else
        total_visible = #ents
      end
    elseif #ents <= need_end then
      total_visible = #ents
    end
  end
end
local truncated = (total_visible ~= nil and total_visible > offset + #visible_ents)
  or (total_visible == nil and #visible_ents >= limit)
local total = total_visible

local want_field = nil
local want_details = args.details == true
if type(args.fields) == "table" and #args.fields > 0 then
  want_field = {}
  local detail_keys = {
    recipe = true, recipe_quality = true, underground_neighbour = true,
    held_stack = true, pickup_position = true, drop_position = true,
    pickup_target = true, drop_target = true, belt_items = true,
    status = true, amount = true, backer_name = true, health = true,
    max_health = true, ammo = true, ammo_count = true,
    bar = true, bar_limited = true, usable_slots = true, inventory_size = true,
    occupied_slots = true, free_unbarred_slots = true,
  }
  for fi = 1, #args.fields do
    local fk = args.fields[fi]
    if type(fk) == "string" and fk ~= "" then
      want_field[fk] = true
      if detail_keys[fk] then want_details = true end
    end
  end
end

local out = {}
local summary = {}
local n = math.min(#visible_ents, limit)
for i = 1, n do
  local e = visible_ents[i]
  local r = {}
  if not want_field or want_field.name then r.name = e.name end
  if not want_field or want_field.type then r.type = e.type end
  if not want_field or want_field.position then r.position = MCP.P(e.position) end
  if (not want_field or want_field.unit_number) and e.unit_number then r.unit_number = e.unit_number end
  if not want_field then
    if e.supports_direction and e.direction ~= 0 then r.direction = MCP.dir(e.direction) end
  elseif want_field.direction and e.supports_direction then
    r.direction = MCP.dir(e.direction)
  end
  if not want_field or want_field.belt_to_ground_type then
    if e.type == "underground-belt" then
      pcall(function() r.belt_to_ground_type = e.belt_to_ground_type end)
    elseif e.type == "entity-ghost" and e.ghost_type == "underground-belt" then
      pcall(function() r.belt_to_ground_type = e.belt_to_ground_type end)
    end
  end
  if (not want_field or want_field.ghost_name) and e.type == "entity-ghost" then
    r.ghost_name = e.ghost_name
  end
  if (not want_field or want_field.force) and e.force and (want_field or e.force.name ~= "player") then
    r.force = e.force.name
  end
  if (not want_field or want_field.quality) and e.quality and (want_field or e.quality.name ~= "normal") then
    r.quality = e.quality.name
  end
  if want_details then
    if not want_field or want_field.recipe or want_field.recipe_quality then
      pcall(function()
        local rec, rq = e.get_recipe()
        if rec then
          if not want_field or want_field.recipe then r.recipe = rec.name end
          if (not want_field or want_field.recipe_quality) and rq and rq.name ~= "normal" then
            r.recipe_quality = rq.name
          end
        end
      end)
    end
    if (not want_field or want_field.underground_neighbour) and e.type == "underground-belt" then
      pcall(function()
        local nb = e.underground_belt_neighbour
        if nb and nb.valid then
          r.underground_neighbour = { unit_number = nb.unit_number, position = MCP.P(nb.position) }
        end
      end)
    end
    if e.type == "inserter" then
      if not want_field or want_field.held_stack then
        pcall(function()
          local hs = e.held_stack
          if hs and hs.valid_for_read then
            r.held_stack = { name = hs.name, count = hs.count }
          end
        end)
      end
      if not want_field or want_field.pickup_position then
        pcall(function() r.pickup_position = MCP.P(e.pickup_position) end)
      end
      if not want_field or want_field.drop_position then
        pcall(function() r.drop_position = MCP.P(e.drop_position) end)
      end
      if not want_field or want_field.pickup_target then
        pcall(function()
          local pt = e.pickup_target
          if pt and pt.valid then r.pickup_target = { name = pt.name, unit_number = pt.unit_number } end
        end)
      end
      if not want_field or want_field.drop_target then
        pcall(function()
          local dt = e.drop_target
          if dt and dt.valid then r.drop_target = { name = dt.name, unit_number = dt.unit_number } end
        end)
      end
    end
    if (not want_field or want_field.belt_items) and (e.type == "transport-belt" or e.type == "underground-belt" or e.type == "splitter" or e.type == "loader" or e.type == "loader-1x1") then
      local tl = MCP.read_transport_lines(e)
      if tl and tl.total_items and next(tl.total_items) then
        r.belt_items = tl.total_items
      end
    end
    if not want_field or want_field.status then r.status = MCP.status_name(e) end
    if (not want_field or want_field.amount) and e.type == "resource" then pcall(function() r.amount = e.amount end) end
    if not want_field or want_field.backer_name then pcall(function() if e.backer_name then r.backer_name = e.backer_name end end) end
    if (not want_field or want_field.ammo or want_field.ammo_count) and (e.type == "ammo-turret" or e.type == "artillery-turret") then
      pcall(function()
        local ainv = e.get_inventory(defines.inventory.turret_ammo)
        if ainv and ainv.valid then
          local tot = 0
          local by_item = {}
          for _, it in pairs(ainv.get_contents()) do
            local cnt = it.count or 0
            tot = tot + cnt
            if cnt > 0 then
              by_item[it.name] = (by_item[it.name] or 0) + cnt
            end
          end
          if not want_field or want_field.ammo_count then r.ammo_count = tot end
          if (not want_field or want_field.ammo) and next(by_item) then r.ammo = by_item end
        end
      end)
    end
    if (not want_field or want_field.bar or want_field.bar_limited or want_field.usable_slots or want_field.inventory_size or want_field.occupied_slots or want_field.free_unbarred_slots)
      and (e.type == "container" or e.type == "logistic-container" or e.type == "cargo-wagon") then
      pcall(function()
        local inv = (e.type == "cargo-wagon") and e.get_inventory(defines.inventory.cargo_wagon) or e.get_inventory(defines.inventory.chest)
        if inv and inv.valid and inv.supports_bar() then
          local sz = #inv
          local b = inv.get_bar()
          local limited = (b <= sz)
          local usable = limited and (b - 1) or sz
          local occ_total, occ_unbarred = 0, 0
          for si = 1, sz do
            local st = inv[si]
            if st and st.valid_for_read then
              occ_total = occ_total + 1
              if si <= usable then occ_unbarred = occ_unbarred + 1 end
            end
          end
          if not want_field or want_field.inventory_size then r.inventory_size = sz end
          if not want_field or want_field.bar_limited then r.bar_limited = limited end
          if not want_field or want_field.usable_slots then r.usable_slots = usable end
          if (not want_field or want_field.bar) and limited then r.bar = b - 1 end
          if not want_field or want_field.occupied_slots then r.occupied_slots = occ_total end
          if not want_field or want_field.free_unbarred_slots then r.free_unbarred_slots = math.max(0, usable - occ_unbarred) end
        end
      end)
    end
    if not want_field or want_field.health or want_field.max_health then
      pcall(function()
        local is_turret = (e.type == "ammo-turret" or e.type == "laser-turret" or e.type == "flamethrower-turret" or e.type == "artillery-turret")
        if e.health and e.max_health and (e.health < e.max_health or (want_field and (want_field.health or want_field.max_health)) or is_turret) then
          if not want_field or want_field.health then r.health = MCP.round(e.health, 1) end
          if not want_field or want_field.max_health then r.max_health = MCP.round(e.max_health, 1) end
        end
      end)
    end
  end
  out[i] = r
  local sk = (e.type == "entity-ghost") and ("ghost:" .. e.ghost_name) or e.name
  summary[sk] = (summary[sk] or 0) + 1
end
local truncation_warning = nil
if truncated then
  local tot_str = total and tostring(total) or (tostring(offset + #out) .. "+")
  local area_tail = (batch_areas and areas_scanned and areas_scanned < #batch_areas)
    and string.format(" (stopped after %d/%d areas)", areas_scanned, #batch_areas)
    or ""
  truncation_warning = string.format(
    "RESULTS TRUNCATED: returned %d of %s matching entities (limit=%d, offset=%d)%s. Unlisted entities are NOT missing! Narrow `area`/`name`/`type`, raise `limit` (up to 2000), or paginate with `offset=%d` instead of falling back to 1-by-1 inspect_entity.",
    #out, tot_str, limit, offset, area_tail, offset + #out
  )
end
return {
  surface = surface.name,
  total = total,
  returned = #out,
  limit = limit,
  offset = (offset > 0) and offset or nil,
  truncated = truncated,
  has_more = truncated or nil,
  next_offset = truncated and (offset + #out) or nil,
  truncation_warning = truncation_warning,
  areas_queried = batch_areas and #batch_areas or nil,
  areas_scanned = batch_areas and areas_scanned or nil,
  per_area_counts = (batch_areas and truncated and per_area_counts) and MCP.arr(per_area_counts) or nil,
  counts_in_returned = summary,
  entities = MCP.arr(out),
}
