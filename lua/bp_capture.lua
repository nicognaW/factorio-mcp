-- bp_capture: create a blueprint string from entities/tiles in an area of the live map
local surface = MCP.surface(args)
local force = MCP.force(args)
local area = MCP.area(args, nil)
if not area then MCP.err("area (or position+radius) is required") end
if args._fair_play then
  local x1, y1, x2, y2 = area[1][1], area[1][2], area[2][1], area[2][2]
  local cx1, cy1 = math.floor(x1 / 32), math.floor(y1 / 32)
  local cx2, cy2 = math.floor(x2 / 32), math.floor(y2 / 32)
  local any_charted = false
  for cx = cx1, cx2 do
    for cy = cy1, cy2 do
      if force.is_chunk_charted(surface, { cx, cy }) then
        any_charted = true
        break
      end
    end
    if any_charted then break end
  end
  if not any_charted then
    MCP.err("target area is completely unexplored (fog of war); explore it first")
  end
end
if args._stream_fx then
  MCP.fx_area(surface, force, area, "[AI] 捕获蓝图区域", { r = 0.35, g = 0.85, b = 1.0, a = 0.96 }, 720)
end
local inv = game.create_inventory(1)
local ok, res = pcall(function()
  local st = inv[1]
  st.set_stack({ name = "blueprint" })
  st.create_blueprint({
    surface = surface, force = force, area = area,
    always_include_tiles = args.include_tiles == true,
    include_entities = args.include_entities ~= false,
    include_modules = args.include_modules ~= false,
    include_station_names = args.include_station_names ~= false,
    include_trains = args.include_trains == true,
    include_fuel = args.include_fuel ~= false,
  })
  if not st.is_blueprint_setup() then MCP.err("nothing blueprintable in that area for force " .. force.name) end
  if args.label then st.label = args.label end
  if args.description then st.blueprint_description = args.description end
  if args.snap_to_grid then
    st.blueprint_snap_to_grid = args.snap_to_grid
    if args.absolute_snapping then st.blueprint_absolute_snapping = true end
  end
  local cost = {}
  pcall(function()
    for _, c in pairs(st.cost_to_build) do
      local k = (c.quality and c.quality ~= "normal") and (c.name .. "@" .. c.quality) or c.name
      cost[k] = (cost[k] or 0) + c.count
    end
  end)
  return { blueprint_string = st.export_stack(), entity_count = st.get_blueprint_entity_count(), cost_to_build = cost }
end)
inv.destroy()
if not ok then error(res, 0) end
return res
