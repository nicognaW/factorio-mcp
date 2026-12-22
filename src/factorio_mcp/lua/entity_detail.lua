-- entity_detail: deep inspection of one entity (by unit_number or name+position)
local e
if args.unit_number then
  e = game.get_entity_by_unit_number(args.unit_number)
  if not e then
    -- most prototypes lack the get-by-unit-number flag: fall back to a scan
    local surfaces = args.surface and { MCP.surface(args) } or game.surfaces
    for _, s in pairs(surfaces) do
      for _, c in pairs(s.find_entities_filtered({ name = args.name, area = args.position and MCP.area(args, args.radius or 8) or nil })) do
        if c.unit_number == args.unit_number then e = c break end
      end
      if e then break end
    end
  end
else
  local surface = MCP.surface(args)
  local pos = args.position or { x = args.x, y = args.y }
  if not pos or pos.x == nil then MCP.err("give unit_number or position") end
  local found = surface.find_entities_filtered({ position = pos, radius = args.radius or 0.5, name = args.name, limit = 8 })
  local best, bd
  for _, f in pairs(found) do
    local d = (f.position.x - pos.x) ^ 2 + (f.position.y - pos.y) ^ 2
    if f.type ~= "resource" and (not bd or d < bd) then best, bd = f, d end
  end
  e = best or found[1]
end
if not e or not e.valid then MCP.err("entity not found") end
local r = { name = e.name, type = e.type, position = MCP.P(e.position), surface = e.surface.name }
local function try(k, f) local ok, v = pcall(f) if ok and v ~= nil then r[k] = v end end
try("unit_number", function() return e.unit_number end)
try("force", function() return e.force.name end)
try("direction", function() if e.supports_direction then return MCP.dir(e.direction) end end)
try("bounding_box", function() return MCP.B(e.bounding_box) end)
try("health", function() if e.max_health and e.max_health > 0 then return { health = MCP.round(e.health, 1), max = e.max_health } end end)
try("status", function() return MCP.status_name(e) end)
try("quality", function() return e.quality and e.quality.name end)
try("ghost_name", function() if e.type == "entity-ghost" then return e.ghost_name end end)
try("backer_name", function() return e.backer_name end)
try("recipe", function() local rec, q = e.get_recipe() if rec then return { name = rec.name, quality = q and q.name } end end)
try("crafting_progress", function() return MCP.round(e.crafting_progress, 3) end)
try("crafting_speed", function() return MCP.round(e.crafting_speed, 4) end)
try("products_finished", function() return e.products_finished end)
try("productivity_bonus", function() if e.productivity_bonus > 0 then return MCP.round(e.productivity_bonus, 4) end end)
try("mining_target", function() if e.mining_target then return { name = e.mining_target.name, amount = e.mining_target.amount } end end)
try("amount", function() if e.type == "resource" then return e.amount end end)
try("energy", function() if e.energy > 0 then return MCP.round(e.energy, 1) end end)
try("electric_network_id", function() return e.electric_network_id end)
try("temperature", function() return MCP.round(e.temperature, 2) end)
try("drop_position", function() return MCP.P(e.drop_position) end)
try("pickup_position", function() return MCP.P(e.pickup_position) end)
try("drop_target", function() if e.drop_target then return MCP.S(e.drop_target) end end)
try("pickup_target", function() if e.pickup_target then return MCP.S(e.pickup_target) end end)
try("filters", function() if e.filter_slot_count and e.filter_slot_count > 0 then local f = {} for i = 1, e.filter_slot_count do local x = e.get_filter(i) if x then f[#f + 1] = MCP.S(x) end end return f end end)
try("fuel", function() if e.burner then return { remaining = MCP.round(e.burner.remaining_burning_fuel, 1), currently_burning = e.burner.currently_burning and e.burner.currently_burning.name.name, inventory = MCP.contents(e.burner.inventory) } end end)
try("inventories", function()
  local inv = {}
  for i = 1, e.get_max_inventory_index() do
    local ii = e.get_inventory(i)
    if ii and #ii > 0 then
      local c = MCP.contents(ii)
      if c and next(c) then
        local n = tostring(i)
        pcall(function() n = ii.name or n end)
        inv[n] = c
      end
    end
  end
  if next(inv) then return inv end
end)
try("fluids", function()
  local fb = e.fluidbox
  if fb and #fb > 0 then
    local fl = {}
    for i = 1, #fb do
      local f = fb[i]
      fl[#fl + 1] = f and { name = f.name, amount = MCP.round(f.amount, 2), temperature = f.temperature and MCP.round(f.temperature, 1) } or "empty"
    end
    return fl
  end
end)
try("electric", function()
  if e.type == "electric-pole" then
    local st = e.electric_network_statistics
    local prod, cons = {}, {}
    -- electric stats: input = consumption, output = production (see LuaFlowStatistics)
    for n, v in pairs(st.input_counts) do cons[n] = v end
    for n, v in pairs(st.output_counts) do prod[n] = v end
    return { network_id = e.electric_network_id, total_energy_produced_by_entity = prod, total_energy_consumed_by_entity = cons, hint = "use the power tool for watt averages" }
  end
end)
try("train", function()
  local t = e.train
  if t then
    local states = MCP.rev(defines.train_state)
    return { id = t.id, state = states[t.state], speed = MCP.round(t.speed, 3), manual_mode = t.manual_mode, station = t.station and t.station.backer_name, cargo = t.get_contents(), fluid = t.get_fluid_contents() }
  end
end)
try("trains_count", function() if e.type == "train-stop" then return e.trains_count end end)
try("trains_limit", function() if e.type == "train-stop" then return e.trains_limit end end)
try("circuit_connected", function()
  local w = {}
  for id, con in pairs(e.get_wire_connectors(false)) do
    if con.connection_count > 0 then
      local targets = {}
      for _, c in pairs(con.connections) do targets[#targets + 1] = { entity = c.target.owner.name, unit_number = c.target.owner.unit_number } end
      w[tostring(id)] = targets
    end
  end
  if next(w) then return w end
end)
try("circuit_signals", function()
  local sig = {}
  for _, wire in pairs({ defines.wire_connector_id.circuit_red, defines.wire_connector_id.circuit_green }) do
    local net = e.get_circuit_network(wire)
    if net and net.signals then
      for _, s in pairs(net.signals) do sig[#sig + 1] = { signal = s.signal.name, type = s.signal.type, count = s.count, wire = wire == defines.wire_connector_id.circuit_red and "red" or "green" } end
    end
  end
  if #sig > 0 then return sig end
end)
try("item_requests", function()
  local p = e.item_request_proxy
  if p then return MCP.S(p.item_requests) end
end)
try("to_be_deconstructed", function() return e.to_be_deconstructed() or nil end)
try("to_be_upgraded", function() return e.to_be_upgraded() or nil end)
try("tags", function() return e.tags end)
return r
