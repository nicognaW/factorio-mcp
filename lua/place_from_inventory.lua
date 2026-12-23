-- place_from_inventory: strictly fair-play hand-placement of ONE entity from the player's
-- own inventory, enforcing real item consumption, real build_distance reach, fog-of-war,
-- manual collision rules, and unlocked-recipe-only checks.
local player = MCP.player(args)
local surface = player.surface
if not surface then MCP.err("player has no active surface") end
local force = player.force

local ent = args.entity
if type(ent) ~= "table" then MCP.err("entity object is required") end
local name = ent.name
if type(name) ~= "string" or name == "" then MCP.err("entity.name is required") end
local x, y = tonumber(ent.x), tonumber(ent.y)
if x == nil or y == nil then MCP.err("entity.x and entity.y must be numbers") end

local proto = prototypes.entity[name]
if not proto then
  return { ok = false, reason = "unknown_entity", name = name }
end

-- Determine the real inventory item(s) required to place this entity.
local items_req = proto.items_to_place_this
if not items_req or #items_req == 0 then
  return { ok = false, reason = "not_player_placeable", name = name }
end

-- Fog-of-war check
if not MCP.is_charted(surface, force, x, y) then
  return { ok = false, reason = "unexplored_fog_of_war", position = { x = x, y = y } }
end

-- Real reach check (honors player.build_distance + entity half-extent)
local ppos = player.position
local reach = 10
pcall(function()
  if player.build_distance and player.build_distance > 0 then
    reach = player.build_distance
  end
end)
local ent_radius = 0.5
pcall(function()
  local bb = proto.collision_box
  if bb then
    local ew = bb.right_bottom.x - bb.left_top.x
    local eh = bb.right_bottom.y - bb.left_top.y
    ent_radius = math.sqrt(ew * ew + eh * eh) * 0.5
  end
end)
local dx, dy = x - ppos.x, y - ppos.y
local dist = math.sqrt(dx * dx + dy * dy)
if dist > reach + ent_radius + 0.5 then
  return {
    ok = false,
    reason = "out_of_reach",
    name = name,
    position = { x = x, y = y },
    player_position = MCP.P(ppos),
    distance = MCP.round(dist, 2),
    max_reach = MCP.round(reach, 2),
  }
end

-- Direction parsing (supports "north"/"east"/"south"/"west" or 0..15)
local dir = defines.direction.north
if ent.direction ~= nil then
  if type(ent.direction) == "number" then
    dir = math.floor(ent.direction) % 16
  elseif type(ent.direction) == "string" then
    local d = defines.direction[string.lower(ent.direction)]
    if d ~= nil then dir = d end
  end
end

-- Unlocked recipe check BEFORE consuming any items
local recipe = ent.recipe
if recipe ~= nil and recipe ~= "" then
  local fr = force.recipes[recipe]
  if not fr then
    return { ok = false, reason = "unknown_recipe", recipe = recipe }
  end
  if not fr.enabled then
    return { ok = false, reason = "recipe_locked", recipe = recipe }
  end
end

-- Strict manual collision check (does not silently overwrite existing player buildings)
local can_manual = surface.can_place_entity({
  name = name,
  position = { x = x, y = y },
  direction = dir,
  force = force,
  build_check_type = defines.build_check_type.manual,
})
local can_script = surface.can_place_entity({
  name = name,
  position = { x = x, y = y },
  direction = dir,
  force = force,
  build_check_type = defines.build_check_type.script,
})
if not (can_manual and can_script) then
  return {
    ok = false,
    reason = "placement_blocked",
    name = name,
    position = { x = x, y = y },
  }
end

-- Check player's actual inventory + cursor stack for the required item
local quality = ent.quality or "normal"
local main_inv = player.get_main_inventory()
local cursor = player.cursor_stack
local chosen_item = nil
local chosen_count = 1
local total_have = 0

for i = 1, #items_req do
  local req = items_req[i]
  local iname = req.name
  local icount = req.count or 1
  local have = 0
  if main_inv and main_inv.valid then
    local ok_c, cnt = pcall(function() return main_inv.get_item_count({ name = iname, quality = quality }) end)
    if ok_c and cnt then have = have + cnt end
  end
  if cursor and cursor.valid_for_read and cursor.name == iname then
    local cq = "normal"
    pcall(function() if cursor.quality then cq = cursor.quality.name or cursor.quality end end)
    if cq == quality then have = have + cursor.count end
  end
  if have >= icount then
    chosen_item = iname
    chosen_count = icount
    total_have = have
    break
  elseif chosen_item == nil then
    chosen_item = iname
    chosen_count = icount
    total_have = have
  end
end

if total_have < chosen_count then
  return {
    ok = false,
    reason = "missing_item",
    name = name,
    item = chosen_item,
    quality = quality,
    required = chosen_count,
    available = total_have,
  }
end

if args.dry_run then
  return {
    ok = true,
    dry_run = true,
    name = name,
    position = { x = x, y = y },
    item = chosen_item,
    quality = quality,
    required = chosen_count,
    available = total_have,
  }
end

-- Deduct the real item from player's inventory (main first, then cursor)
local to_remove = chosen_count
local removed_main = 0
local removed_cursor = 0
if main_inv and main_inv.valid and to_remove > 0 then
  local ok_r, r = pcall(function() return main_inv.remove({ name = chosen_item, count = to_remove, quality = quality }) end)
  if ok_r and r then
    removed_main = r
    to_remove = to_remove - r
  end
end
if to_remove > 0 and cursor and cursor.valid_for_read and cursor.name == chosen_item then
  local cq = "normal"
  pcall(function() if cursor.quality then cq = cursor.quality.name or cursor.quality end end)
  if cq == quality then
    local take = math.min(cursor.count, to_remove)
    cursor.count = cursor.count - take
    removed_cursor = take
    to_remove = to_remove - take
  end
end

if to_remove > 0 then
  -- Refund partial removal defensively
  if removed_main > 0 and main_inv and main_inv.valid then
    pcall(function() main_inv.insert({ name = chosen_item, count = removed_main, quality = quality }) end)
  end
  return { ok = false, reason = "missing_item", item = chosen_item, required = chosen_count }
end

-- Create the entity cleanly with raise_built = true
local spec = {
  name = name,
  position = { x = x, y = y },
  direction = dir,
  force = force,
  player = player,
  raise_built = true,
  create_build_effect_smoke = true,
}
if quality ~= "normal" then spec.quality = quality end

local created = surface.create_entity(spec)
if not created or not created.valid then
  -- Refund immediately if creation unexpectedly failed
  if main_inv and main_inv.valid then
    pcall(function() main_inv.insert({ name = chosen_item, count = chosen_count, quality = quality }) end)
  end
  return { ok = false, reason = "create_failed", name = name, position = { x = x, y = y } }
end

-- Apply optional post-placement configuration (free player clicks: recipe, chest bar, inserter filters)
local applied_recipe = nil
if recipe ~= nil and recipe ~= "" then
  local ok_rec = pcall(function()
    created.set_recipe(recipe, quality ~= "normal" and quality or nil)
    applied_recipe = recipe
  end)
  if not ok_rec then
    pcall(function() created.set_recipe(recipe); applied_recipe = recipe end)
  end
end

if ent.bar ~= nil then
  pcall(function()
    local inv = created.get_inventory(defines.inventory.chest)
    if inv and inv.supports_bar() then inv.set_bar(math.floor(tonumber(ent.bar)) + 1) end
  end)
end

if type(ent.filters) == "table" then
  pcall(function()
    created.use_filters = true
    for idx, fname in ipairs(ent.filters) do
      if type(fname) == "string" then
        created.set_filter(idx, { name = fname })
      end
    end
  end)
end

-- Real build feedback: sound + floating "-1 item" text + crisp emerald build reticle
pcall(function() player.play_sound({ path = "utility/build_small" }) end)
pcall(function()
  player.create_local_flying_text({
    text = string.format("-%d %s", chosen_count, chosen_item),
    position = created.position,
    color = { r = 0.35, g = 0.92, b = 1.0 },
  })
end)
if args._stream_fx then
  MCP.fx_entity(surface, force, created, "[AI] 放置: " .. MCP.cn_name(name), { r = 0.25, g = 0.92, b = 0.55, a = 0.96 }, 360)
end

local remaining = 0
if main_inv and main_inv.valid then
  local ok_rem, rem = pcall(function() return main_inv.get_item_count({ name = chosen_item, quality = quality }) end)
  if ok_rem and rem then remaining = rem end
end

return {
  ok = true,
  entity = {
    name = created.name,
    unit_number = created.unit_number,
    position = MCP.P(created.position),
    direction = MCP.dir(created.direction),
    recipe = applied_recipe,
  },
  consumed = {
    item = chosen_item,
    count = chosen_count,
    quality = quality,
  },
  remaining_in_inventory = remaining,
}
