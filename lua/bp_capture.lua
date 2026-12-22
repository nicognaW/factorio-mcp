-- bp_capture: create a blueprint string from entities/tiles in an area of the live map
local surface = MCP.surface(args)
local force = MCP.force(args)
local area = MCP.area(args, nil)
if not area then MCP.err("area (or position+radius) is required") end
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
