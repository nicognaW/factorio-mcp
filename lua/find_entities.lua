-- find_entities: filtered entity search in an area (or whole surface)
local surface = MCP.surface(args)
local viewer_force = MCP.force(args)
local fair = args._fair_play == true
local filter = {}
local area = MCP.area(args, nil)
if area then filter.area = area end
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
local limit = args.limit or 200
if not fair then
  -- fetch limit+1 so we know if truncated without always doing a full-surface count
  filter.limit = limit + 1
end
local ents = surface.find_entities_filtered(filter)
local visible_ents = ents
if fair then
  visible_ents = {}
  for i = 1, #ents do
    local e = ents[i]
    if MCP.can_see(surface, force, e) then
      visible_ents[#visible_ents + 1] = e
      if #visible_ents > limit and area == nil and args.count_total ~= true then break end
    end
  end
end
local truncated = #visible_ents > limit
local total
if not truncated then
  total = #visible_ents
elseif fair then
  if area ~= nil or args.count_total == true then total = #visible_ents end
elseif area ~= nil or args.count_total == true then
  filter.limit = nil
  total = surface.count_entities_filtered(filter)
end
local out = {}
local summary = {}
local n = math.min(#visible_ents, limit)
for i = 1, n do
  local e = visible_ents[i]
  local r = { name = e.name, type = e.type, position = MCP.P(e.position) }
  if e.unit_number then r.unit_number = e.unit_number end
  if e.supports_direction and e.direction ~= 0 then r.direction = MCP.dir(e.direction) end
  if e.type == "underground-belt" then
    pcall(function() r.belt_to_ground_type = e.belt_to_ground_type end)
  elseif e.type == "entity-ghost" then
    r.ghost_name = e.ghost_name
    if e.ghost_type == "underground-belt" then
      pcall(function() r.belt_to_ground_type = e.belt_to_ground_type end)
    end
  end
  if e.force and e.force.name ~= "player" then r.force = e.force.name end
  if e.quality and e.quality.name ~= "normal" then r.quality = e.quality.name end
  if args.details then
    pcall(function()
      local rec, rq = e.get_recipe()
      if rec then
        r.recipe = rec.name
        if rq and rq.name ~= "normal" then r.recipe_quality = rq.name end
      end
    end)
    if e.type == "underground-belt" then
      pcall(function()
        local nb = e.underground_belt_neighbour
        if nb and nb.valid then
          r.underground_neighbour = { unit_number = nb.unit_number, position = MCP.P(nb.position) }
        end
      end)
    end
    if e.type == "inserter" then
      pcall(function()
        local hs = e.held_stack
        if hs and hs.valid_for_read then
          r.held_stack = { name = hs.name, count = hs.count }
        end
      end)
      pcall(function() r.pickup_position = MCP.P(e.pickup_position) end)
      pcall(function() r.drop_position = MCP.P(e.drop_position) end)
      pcall(function()
        local pt = e.pickup_target
        if pt and pt.valid then r.pickup_target = { name = pt.name, unit_number = pt.unit_number } end
      end)
      pcall(function()
        local dt = e.drop_target
        if dt and dt.valid then r.drop_target = { name = dt.name, unit_number = dt.unit_number } end
      end)
    end
    if e.type == "transport-belt" or e.type == "underground-belt" or e.type == "splitter" or e.type == "loader" or e.type == "loader-1x1" then
      local tl = MCP.read_transport_lines(e)
      if tl and tl.total_items and next(tl.total_items) then
        r.belt_items = tl.total_items
      end
    end
    r.status = MCP.status_name(e)
    if e.type == "resource" then pcall(function() r.amount = e.amount end) end
    pcall(function() if e.backer_name then r.backer_name = e.backer_name end end)
    pcall(function() if e.health and e.max_health and e.health < e.max_health then r.health = MCP.round(e.health, 1) end end)
  end
  out[i] = r
  local sk = (e.type == "entity-ghost") and ("ghost:" .. e.ghost_name) or e.name
  summary[sk] = (summary[sk] or 0) + 1
end
return { surface = surface.name, total = total, returned = #out, truncated = truncated, counts_in_returned = summary, entities = MCP.arr(out) }
