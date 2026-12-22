-- production_stats: item/fluid production & consumption for a force on a surface
local force = MCP.force(args)
local surface = MCP.surface(args)
local pidx = defines.flow_precision_index
local precision = pidx[args.precision or "one_minute"] or pidx.one_minute
local seconds = ({ five_seconds = 5, one_minute = 60, ten_minutes = 600, one_hour = 3600, ten_hours = 36000, fifty_hours = 180000, two_hundred_fifty_hours = 900000, one_thousand_hours = 3600000 })[args.precision or "one_minute"] or 60
local function collect(stats)
  local rows = {}
  local names = {}
  for n, _ in pairs(stats.input_counts) do names[n] = true end
  for n, _ in pairs(stats.output_counts) do names[n] = true end
  for n, _ in pairs(names) do
    if not args.names or args.names[n] then
      local prod = stats.get_flow_count({ name = n, category = "input", precision_index = precision, count = true })
      local cons = stats.get_flow_count({ name = n, category = "output", precision_index = precision, count = true })
      rows[#rows + 1] = {
        name = n,
        produced_per_min = MCP.round(prod / seconds * 60, 2),
        consumed_per_min = MCP.round(cons / seconds * 60, 2),
        produced_total = stats.input_counts[n] or 0,
        consumed_total = stats.output_counts[n] or 0,
      }
    end
  end
  local sort_key = args.sort or "produced_per_min"
  table.sort(rows, function(a, b) return (a[sort_key] or 0) > (b[sort_key] or 0) end)
  local limit = args.limit or 40
  local out = {}
  for i = 1, math.min(limit, #rows) do out[i] = rows[i] end
  return out, #rows
end
if args.names then
  local set = {}
  for _, n in pairs(args.names) do set[n] = true end
  args.names = set
end
local r = { force = force.name, surface = surface.name, window = args.precision or "one_minute" }
local items, ni = collect(force.get_item_production_statistics(surface))
local fluids, nf = collect(force.get_fluid_production_statistics(surface))
r.items, r.item_count = items, ni
r.fluids, r.fluid_count = fluids, nf
if args.include_kills then
  local k = force.get_kill_count_statistics(surface)
  r.kills = k.input_counts
  r.losses = k.output_counts
end
if args.include_pollution then
  pcall(function()
    local ps = game.get_pollution_statistics(surface)
    r.pollution_produced_by = ps.input_counts
    r.pollution_absorbed_by = ps.output_counts
  end)
end
return r
