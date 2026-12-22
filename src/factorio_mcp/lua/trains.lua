-- trains: train stops and trains (state, schedule, cargo)
local surface = args.surface and MCP.surface(args) or nil
local force = MCP.force(args)
local states = MCP.rev(defines.train_state)
local r = { stops = {}, trains = {} }
local sfilter = { type = "train-stop", force = force }
local surfaces = surface and { surface } or game.surfaces
for _, s in pairs(surfaces) do
  for _, st in pairs(s.find_entities_filtered(sfilter)) do
    r.stops[#r.stops + 1] = { name = st.backer_name, surface = s.name, position = MCP.P(st.position), unit_number = st.unit_number, trains_count = st.trains_count, trains_limit = st.trains_limit < 4294967295 and st.trains_limit or nil }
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
    pcall(function() e.cargo = t.get_contents() end)
    pcall(function() e.fluids = t.get_fluid_contents() end)
    pcall(function()
      local sch = t.get_schedule()
      e.group = sch.group
      e.current_record = sch.current
      local recs = {}
      for _, rec in pairs(sch.get_records() or {}) do
        local conds = {}
        for _, c in pairs(rec.wait_conditions or {}) do conds[#conds + 1] = c.type end
        recs[#recs + 1] = { station = rec.station, temporary = rec.temporary, wait = conds }
      end
      e.schedule = recs
    end)
    r.trains[#r.trains + 1] = e
  end
end
r.train_count = n
return r
