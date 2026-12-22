-- trains: train stops and trains (state, schedule, interrupts, cargo)
local surface = args.surface and MCP.surface(args) or nil
local force = MCP.force(args)
local states = MCP.rev(defines.train_state)
local stops, trains_out = {}, {}
local sfilter = { type = "train-stop", force = force }
local surfaces = surface and { surface } or game.surfaces
local stops_limit = args.stops_limit or 100
local stop_total = 0
for _, s in pairs(surfaces) do
  local found = s.find_entities_filtered(sfilter)
  for i = 1, #found do
    stop_total = stop_total + 1
    if #stops < stops_limit then
      local st = found[i]
      stops[#stops + 1] = {
        name = st.backer_name, surface = s.name, position = MCP.P(st.position),
        unit_number = st.unit_number, trains_count = st.trains_count,
        trains_limit = st.trains_limit < 4294967295 and st.trains_limit or nil,
      }
    end
  end
end
local limit = args.limit or 100
local n = 0
for _, t in pairs(game.train_manager.get_trains({ force = force, surface = surface })) do
  n = n + 1
  if n <= limit then
    local e = { id = t.id, state = states[t.state], manual_mode = t.manual_mode, speed = MCP.round(t.speed, 3), station = t.station and t.station.backer_name }
    pcall(function() e.position = MCP.P(t.front_stock.position) e.surface = t.front_stock.surface.name end)
    e.locomotives = #t.locomotives.front_movers + #t.locomotives.back_movers
    e.cargo_wagons = #t.cargo_wagons
    e.fluid_wagons = #t.fluid_wagons
    pcall(function() e.cargo = MCP.arr(t.get_contents()) end)
    pcall(function() e.fluids = t.get_fluid_contents() end)
    pcall(function()
      local sch = t.get_schedule()
      e.group = sch.group
      e.current_record = sch.current
      local recs = {}
      for _, rec in pairs(sch.get_records() or {}) do
        local conds = {}
        for _, c in pairs(rec.wait_conditions or {}) do conds[#conds + 1] = c.type end
        local row = { station = rec.station, temporary = rec.temporary or nil, wait = MCP.arr(conds) }
        if not rec.station and rec.rail and rec.rail.valid then row.rail_position = MCP.P(rec.rail.position) end
        recs[#recs + 1] = row
      end
      e.schedule = MCP.arr(recs)
      local ints = sch.get_interrupts()
      if ints and #ints > 0 then
        local ilist = {}
        for _, intr in pairs(ints) do ilist[#ilist + 1] = intr.name end
        e.interrupts = ilist
      end
    end)
    trains_out[#trains_out + 1] = e
  end
end
return {
  stop_count = stop_total,
  stops_truncated = stop_total > #stops or nil,
  stops = MCP.arr(stops),
  train_count = n,
  trains_truncated = n > #trains_out or nil,
  trains = MCP.arr(trains_out),
}
