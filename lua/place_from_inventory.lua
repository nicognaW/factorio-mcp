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

-- Underground belt / loader type parsing ("input" | "output")
local is_typed_belt = (proto.type == "underground-belt" or proto.type == "loader" or proto.type == "loader-1x1")
local raw_btype = ent.type
if raw_btype == nil then raw_btype = ent.belt_to_ground_type end
if raw_btype == nil then raw_btype = ent.underground_type end
if raw_btype == nil then raw_btype = ent.loader_type end
local belt_type = nil
if raw_btype ~= nil and raw_btype ~= "" then
  local low_t = string.lower(tostring(raw_btype))
  if low_t == "input" or low_t == "output" then
    if is_typed_belt then belt_type = low_t end
  elseif is_typed_belt then
    return {
      ok = false,
      reason = "invalid_underground_type",
      name = name,
      type = tostring(raw_btype),
      expected = MCP.arr({ "input", "output" }),
    }
  end
end

-- Direction parsing (supports "north"/"east"/"south"/"west" or 0..15)
local dir = defines.direction.north
local has_explicit_dir = (ent.direction ~= nil)
if has_explicit_dir then
  if type(ent.direction) == "number" then
    dir = math.floor(ent.direction) % 16
  elseif type(ent.direction) == "string" then
    local d = defines.direction[string.lower(ent.direction)]
    if d ~= nil then dir = d end
  end
end

local recipe = ent.recipe
-- Inherit direction / underground type / unlocked recipe from same-tile blueprint ghost if omitted
local inherited_from_ghost = false
pcall(function()
  local ghosts = surface.find_entities_filtered({
    force = force,
    type = "entity-ghost",
    position = { x, y },
    radius = 0.5,
  })
  for _, g in ipairs(ghosts) do
    if g.valid and g.ghost_name == name then
      if not has_explicit_dir and g.direction ~= nil then
        dir = g.direction
        inherited_from_ghost = true
      end
      if is_typed_belt and belt_type == nil then
        local ok_bt, gbt = pcall(function()
          if proto.type == "underground-belt" then return g.belt_to_ground_type end
          return g.loader_type
        end)
        if ok_bt and (gbt == "input" or gbt == "output") then
          belt_type = gbt
          inherited_from_ghost = true
        end
      end
      if recipe == nil or recipe == "" then
        local ok_gr, gr = pcall(function() return g.get_recipe() end)
        if ok_gr and gr and gr.name then
          local fr = force.recipes[gr.name]
          if fr and fr.enabled then
            recipe = gr.name
            inherited_from_ghost = true
          end
        end
      end
      break
    end
  end
end)

-- Unlocked recipe check BEFORE consuming any items
if recipe ~= nil and recipe ~= "" then
  local fr = force.recipes[recipe]
  if not fr then
    return { ok = false, reason = "unknown_recipe", recipe = recipe }
  end
  if not fr.enabled then
    return { ok = false, reason = "recipe_locked", recipe = recipe }
  end
end

-- Strict manual collision check (does not silently overwrite or stack on existing player buildings,
-- including same fast_replaceable_group entities like AM1 over AM2 where Factorio 2.1 can_place_entity returns true!)
local same_group_blocker = nil
pcall(function()
  local my_frg = proto.fast_replaceable_group
  local hits = surface.find_entities_filtered({ force = force, position = { x, y }, radius = 0.35 })
  for _, e in ipairs(hits) do
    if e.valid and e.type ~= "entity-ghost" and e.type ~= "character" and e.type ~= "resource" and e.type ~= "item-entity" then
      local e_frg = e.prototype and e.prototype.fast_replaceable_group
      if e.name == name or (my_frg and my_frg ~= "" and e_frg == my_frg) then
        same_group_blocker = { unit_number = e.unit_number, name = e.name, position = MCP.P(e.position) }
        break
      end
    end
  end
end)
if same_group_blocker then
  return {
    ok = false,
    reason = "placement_blocked",
    same_group_conflict = true,
    existing_entity = same_group_blocker,
    name = name,
    position = { x = x, y = y },
  }
end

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
if belt_type ~= nil then spec.type = belt_type end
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

local ent_out = {
  name = created.name,
  unit_number = created.unit_number,
  position = MCP.P(created.position),
  direction = MCP.dir(created.direction),
  recipe = applied_recipe,
}
if created.type == "underground-belt" then
  pcall(function()
    ent_out.belt_to_ground_type = created.belt_to_ground_type
    local nb = created.underground_belt_neighbour
    if nb and nb.valid then
      ent_out.underground_neighbour = { unit_number = nb.unit_number, position = MCP.P(nb.position) }
    end
  end)
elseif created.type == "loader" or created.type == "loader-1x1" then
  pcall(function() ent_out.loader_type = created.loader_type end)
end
pcall(function()
  local ep = created.prototype.electric_energy_source_prototype
  if ep ~= nil and created.type ~= "electric-pole" then
    local nid = created.electric_network_id
    local has_pole = (nid ~= nil)
    ent_out.powered = has_pole
    if has_pole then
      ent_out.electric_network_id = nid
    else
      ent_out.power_warning = "no_electric_pole_coverage"
    end
  end
end)

pcall(function()
  local mb_warn = MCP.check_belt_contamination_risk(surface, force, created)
  if mb_warn then
    ent_out.mixed_belt_warning = mb_warn
  end
end)

return {
  ok = true,
  entity = ent_out,
  mixed_belt_warning = ent_out.mixed_belt_warning,
  inherited_from_ghost = inherited_from_ghost or nil,
  consumed = {
    item = chosen_item,
    count = chosen_count,
    quality = quality,
  },
  remaining_in_inventory = remaining,
}
