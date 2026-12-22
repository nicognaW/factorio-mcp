--#include _bp_records
-- bp_build: place a blueprint (string or library record) on the map as ghosts (optionally revive them)
local surface = MCP.surface(args)
local force = MCP.force(args)
local pos = args.position or { x = args.x or 0, y = args.y or 0 }
local dir = args.direction
if type(dir) == "string" then dir = defines.direction[dir] end
local modes = defines.build_mode
local mode = modes[args.build_mode or "forced"] or modes.forced
local by_player = nil
if args.by_player == true then
  by_player = MCP.player(args)
elseif args.by_player then
  by_player = MCP.player({ player = args.by_player })
end
local inv = game.create_inventory(1)
local ok, res = pcall(function()
  local bp
  local import_code
  if args.path then
    bp = resolve(args)
  else
    local text = args.text or (args.upload_key and MCP.take_upload(args.upload_key))
    if not text then MCP.err("blueprint text missing") end
    import_code = inv[1].import_stack(text)
    if import_code == 1 then MCP.err("blueprint string import failed") end
    bp = inv[1]
  end
  -- descend into books
  local depth = 0
  local function is_book(x)
    if x.object_name == "LuaRecord" then return x.type == "blueprint-book" end
    return x.is_blueprint_book
  end
  if bp.object_name == "LuaRecord" and bp.is_preview then
    MCP.err("this library record is only a preview (its owner is offline or it is not synced) - it cannot be built")
  end
  while is_book(bp) do
    depth = depth + 1
    if depth > 10 then MCP.err("book nesting too deep") end
    local idx = (args.book_index and args.book_index[depth])
    if bp.object_name == "LuaRecord" then
      if not idx then
        local who = by_player or MCP.player(args, true)
        if who then pcall(function() idx = bp.get_active_index(who) end) end
        if idx and not bp.contents[idx] then idx = nil end
      end
      if not idx then for k, _ in pairs(bp.contents) do if not idx or k < idx then idx = k end end end
      bp = idx and bp.contents[idx]
    else
      local binv = bp.get_inventory(defines.inventory.item_main)
      idx = idx or bp.active_index or 1
      if idx < 1 or idx > #binv then MCP.err("book index " .. tostring(idx) .. " out of range 1.." .. #binv) end
      bp = binv[idx]
      if not bp.valid_for_read then bp = nil end
    end
    if not bp then MCP.err("no blueprint at book index " .. tostring(idx) .. " (book slots are 1-based)") end
    if bp.object_name == "LuaRecord" and bp.is_preview then
      MCP.err("selected record inside book is only a preview (owner offline / not synced) - it cannot be built")
    end
  end
  local is_bp = (bp.object_name == "LuaRecord" and bp.type == "blueprint") or (bp.object_name ~= "LuaRecord" and bp.is_blueprint)
  if not is_bp then MCP.err("selected item is not a blueprint") end
  if not bp.is_blueprint_setup() then MCP.err("blueprint is empty") end
  local expected = bp.get_blueprint_entity_count()
  local ghosts = bp.build_blueprint({
    surface = surface, force = force, position = pos, direction = dir,
    build_mode = mode, skip_fog_of_war = args.skip_fog_of_war == true,
    by_player = by_player, raise_built = args.raise_built == true,
  })
  local counts, revived, failed, placed_entities = {}, 0, 0, 0
  local minx, miny, maxx, maxy
  for _, g in pairs(ghosts) do
    if g.valid then
      local n
      if g.type == "entity-ghost" then
        n = g.ghost_name
        if g.quality and g.quality.name ~= "normal" then n = n .. "@" .. g.quality.name end
        placed_entities = placed_entities + 1
      elseif g.type == "tile-ghost" then
        n = "tile:" .. g.ghost_name
      else
        n = g.name
        placed_entities = placed_entities + 1
      end
      counts[n] = (counts[n] or 0) + 1
      local p = g.position
      minx = math.min(minx or p.x, p.x) miny = math.min(miny or p.y, p.y)
      maxx = math.max(maxx or p.x, p.x) maxy = math.max(maxy or p.y, p.y)
    end
  end
  if args.revive then
    -- Order: tile-ghosts (landfill/platform foundation) -> rail supports/ramps -> other entity-ghosts -> retry pass
    local tile_g, support_g, other_g = {}, {}, {}
    for _, g in pairs(ghosts) do
      if g.valid then
        if g.type == "tile-ghost" then tile_g[#tile_g + 1] = g
        elseif g.type == "entity-ghost" then
          local gn = g.ghost_name
          if gn == "rail-support" or gn == "rail-ramp" then support_g[#support_g + 1] = g
          else other_g[#other_g + 1] = g end
        end
      end
    end
    local retry = {}
    local function do_list(list, save_retry)
      for _, g in ipairs(list) do
        if g.valid then
          local okr, a = pcall(function() return g.revive({ raise_revive = args.raise_built == true }) end)
          if okr and a then revived = revived + 1
          elseif save_retry then retry[#retry + 1] = g
          else failed = failed + 1 end
        end
      end
    end
    do_list(tile_g, false)
    do_list(support_g, true)
    do_list(other_g, true)
    if #retry > 0 then do_list(retry, false) end
  end
  return {
    surface = surface.name, force = force.name, position = MCP.P(pos),
    ghosts_created = #ghosts, by_name = counts,
    revived = args.revive and revived or nil,
    revive_failed = (args.revive and failed > 0) and failed or nil,
    import_code = import_code, blueprint_entities = expected,
    not_placed = (expected > placed_entities) and (expected - placed_entities) or nil,
    extent = minx and { left_top = { x = minx, y = miny }, right_bottom = { x = maxx, y = maxy } } or nil,
    note = (expected > placed_entities) and "some entities were not placed (blocked by existing entities/water or out of bounds) - check render_map, move, or use build_mode='superforced'" or nil,
  }
end)
inv.destroy()
if not ok then error(res, 0) end
return res
