-- entity_detail: deep inspection of one entity (by unit_number or name+position) or batch `targets` (up to 128)
local function serialize_entity(e, spec)
  local r = { name = e.name, type = e.type, position = MCP.P(e.position), surface = e.surface.name }
  local function try(k, f) local ok, v = pcall(f) if ok and v ~= nil then r[k] = v end end
  try("unit_number", function() return e.unit_number end)
  try("force", function() return e.force.name end)
  try("direction", function() if e.supports_direction then return MCP.dir(e.direction) end end)
  try("mirroring", function() if e.mirroring then return true end end)
  try("rail_layer", function() return e.rail_layer end)
  try("bounding_box", function() return MCP.B(e.bounding_box) end)
  try("health", function() if e.max_health and e.max_health > 0 then return { health = MCP.round(e.health, 1), max = e.max_health } end end)
  try("status", function() return MCP.status_name(e) end)
  try("quality", function() return e.quality and e.quality.name end)
  try("ghost_name", function() if e.type == "entity-ghost" then return e.ghost_name end end)
  try("backer_name", function() return e.backer_name end)
  try("recipe", function() local rec, q = e.get_recipe() if rec then return { name = rec.name, quality = q and q.name } end end)
  try("recipe_ingredients", function()
    local rec = e.get_recipe()
    if rec and rec.ingredients and #rec.ingredients > 0 then
      local out = {}
      for _, ing in ipairs(rec.ingredients) do
        out[#out + 1] = { name = ing.name, type = ing.type or "item", amount = ing.amount }
      end
      return MCP.arr(out)
    end
  end)
  try("missing_ingredients", function()
    local rec = e.get_recipe()
    if rec and rec.ingredients and #rec.ingredients > 0 then
      local inp = nil
      local inp_idx = defines.inventory.crafter_input or defines.inventory.assembling_machine_input
      pcall(function() if inp_idx then inp = e.get_inventory(inp_idx) end end)
      local fluid_have = {}
      pcall(function()
        for i = 1, (e.fluids_count or 0) do
          local fl = e.get_fluid(i)
          if fl and fl.name then fluid_have[fl.name] = (fluid_have[fl.name] or 0) + (fl.amount or 0) end
        end
      end)
      local miss = {}
      for _, ing in ipairs(rec.ingredients) do
        local have = 0
        if ing.type == "fluid" then
          have = fluid_have[ing.name] or 0
        elseif inp and inp.valid then
          have = inp.get_item_count(ing.name) or 0
        end
        if have < (ing.amount or 1) then
          miss[#miss + 1] = { name = ing.name, type = ing.type or "item", required = ing.amount, have = MCP.round(have, 2), missing = MCP.round((ing.amount or 1) - have, 2) }
        end
      end
      if #miss > 0 then return MCP.arr(miss) end
    end
  end)
  try("ingredient_feeds", function()
    local st = e.status
    local is_starved = (
      st == defines.entity_status.item_ingredient_shortage
      or st == defines.entity_status.no_ingredients
      or st == defines.entity_status.missing_science_packs
      or st == defines.entity_status.no_input_fluid
      or st == defines.entity_status.fluid_ingredient_shortage
    )
    if is_starved and (e.type == "assembling-machine" or e.type == "rocket-silo" or e.type == "furnace" or e.type == "lab") then
      local fd = MCP.diagnose_machine_feeds(e.surface, e.force, e, {
        trace_upstream = true,
        include_nearest_source = true,
        nearest_source_radius = 30,
        fair = args._fair_play == true,
      })
      if fd and fd.ingredient_feeds then return fd.ingredient_feeds end
    end
  end)
  try("crafting_progress", function() return MCP.round(e.crafting_progress, 3) end)
  try("crafting_speed", function() return MCP.round(e.crafting_speed, 4) end)
  try("products_finished", function() return e.products_finished end)
  try("productivity_bonus", function() if e.productivity_bonus > 0 then return MCP.round(e.productivity_bonus, 4) end end)
  try("beacons_count", function() if e.beacons_count and e.beacons_count > 0 then return e.beacons_count end end)
  try("effects", function()
    local eff = e.effects
    if eff then
      local out = {}
      for k, v in pairs(eff) do if type(v) == "number" and math.abs(v) > 1e-9 then out[k] = MCP.round(v, 4) end end
      if next(out) then return out end
    end
  end)
  try("mining_target", function() if e.mining_target then return { name = e.mining_target.name, amount = e.mining_target.amount } end end)
  try("amount", function() if e.type == "resource" then return e.amount end end)
  try("energy", function() if e.energy > 0 then return MCP.round(e.energy, 1) end end)
  try("electric_network_id", function() return e.electric_network_id end)
  try("temperature", function() return MCP.round(e.temperature, 2) end)
  try("drop_position", function() return MCP.P(e.drop_position) end)
  try("pickup_position", function() return MCP.P(e.pickup_position) end)
  try("drop_target", function() if e.drop_target then return MCP.S(e.drop_target) end end)
  try("pickup_target", function() if e.pickup_target then return MCP.S(e.pickup_target) end end)
  try("held_stack", function()
    if e.type == "inserter" then
      local hs = e.held_stack
      if hs and hs.valid_for_read then
        local out = { name = hs.name, count = hs.count }
        if hs.quality and hs.quality.name ~= "normal" then out.quality = hs.quality.name end
        return out
      end
    end
  end)
  try("inserter_jam", function()
    if e.type == "inserter" then
      return MCP.inspect_inserter_jam(e)
    end
  end)
  try("transport_lines", function()
    return MCP.read_transport_lines(e)
  end)
  try("upstream_trace", function()
    local do_trace = (spec and spec.trace_upstream == true) or (args.trace_upstream == true)
    if do_trace and (e.type == "transport-belt" or e.type == "underground-belt" or e.type == "splitter" or e.type == "loader" or e.type == "loader-1x1") then
      local t_items = (spec and spec.trace_items) or args.trace_items
      local m_steps = (spec and spec.max_steps) or args.max_steps or 32
      return MCP.trace_belt_upstream(e.surface, e.force, e, t_items, m_steps)
    end
  end)
  try("downstream_trace", function()
    local do_trace = (spec and spec.trace_downstream == true) or (args.trace_downstream == true)
    if do_trace and (e.type == "transport-belt" or e.type == "underground-belt" or e.type == "splitter" or e.type == "loader" or e.type == "loader-1x1") then
      local t_items = (spec and spec.trace_items) or args.trace_items
      local m_steps = (spec and spec.max_steps) or args.max_steps or 96
      return MCP.trace_belt_downstream(e.surface, e.force, e, t_items, m_steps)
    end
  end)
  try("splitter", function()
    if e.type == "splitter" then
      local sf = MCP.serialize_item_filter(e.splitter_filter)
      return {
        input_priority = e.splitter_input_priority,
        output_priority = e.splitter_output_priority,
        filter = sf,
      }
    end
  end)
  try("underground_belt", function()
    if e.type == "underground-belt" then
      local nb = e.underground_belt_neighbour
      return {
        belt_to_ground_type = e.belt_to_ground_type,
        neighbour = nb and { unit_number = nb.unit_number, position = MCP.P(nb.position) } or nil,
      }
    end
  end)
  try("pipe_to_ground", function()
    if e.type == "pipe-to-ground" then
      return MCP.inspect_underground_pipe(e.surface, e.force, e)
    end
  end)
  try("loader_type", function() if e.type == "loader" or e.type == "loader-1x1" then return e.loader_type end end)
  try("filters", function()
    if e.filter_slot_count and e.filter_slot_count > 0 then
      local f = {}
      for i = 1, e.filter_slot_count do
        local x = e.get_filter(i)
        if x then
          f[#f + 1] = MCP.serialize_item_filter(x, i) or MCP.S(x)
        end
      end
      if #f > 0 then return MCP.arr(f) end
    end
  end)
  try("fuel", function()
    if e.burner then
      local cb = e.burner.currently_burning
      local res = {
        remaining = MCP.round(e.burner.remaining_burning_fuel, 1),
        currently_burning = cb and cb.name.name or nil,
        currently_burning_quality = cb and cb.quality and cb.quality.name ~= "normal" and cb.quality.name or nil,
        inventory = MCP.contents(e.burner.inventory),
      }
      local br = MCP.contents(e.burner.burnt_result_inventory)
      if br and next(br) then res.burnt_result = br end
      return res
    end
  end)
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
  pcall(function()
    local inv = nil
    local t = e.type
    if t == "container" or t == "logistic-container" then
      inv = e.get_inventory(defines.inventory.chest)
    elseif t == "cargo-wagon" then
      inv = e.get_inventory(defines.inventory.cargo_wagon)
    elseif t == "car" or t == "spider-vehicle" then
      inv = e.get_inventory(defines.inventory.car_trunk)
    end
    if inv and inv.valid then
      local sz = #inv
      r.inventory_size = sz
      if inv.supports_bar() then
        local b = inv.get_bar()
        local limited = (b <= sz)
        local usable = limited and (b - 1) or sz
        local occ_total, occ_unbarred, beyond_items = 0, 0, 0
        for si = 1, sz do
          local st = inv[si]
          if st and st.valid_for_read then
            occ_total = occ_total + 1
            if si <= usable then
              occ_unbarred = occ_unbarred + 1
            else
              beyond_items = beyond_items + (st.count or 0)
            end
          end
        end
        r.bar_limited = limited
        r.usable_slots = usable
        r.occupied_slots = occ_total
        r.free_unbarred_slots = math.max(0, usable - occ_unbarred)
        if limited then
          r.bar = b - 1
        end
        if limited and beyond_items > 0 then
          r.items_beyond_bar = beyond_items
          r.bar_note = string.format(
            "bar=%d is active (inserters stop at slot %d), with %d existing item(s) still in barred slots until consumed/removed.",
            b - 1, b - 1, beyond_items
          )
        end
      end
    end
  end)
  try("fluids", function()
    -- Factorio 2.1 replaced LuaEntity.fluidbox with fluids_count / get_fluid(i) / get_fluid_capacity(i)
    local n = e.fluids_count
    if n and n > 0 then
      local fl = {}
      for i = 1, n do
        local f = e.get_fluid(i)
        local cap
        pcall(function() cap = e.get_fluid_capacity(i) end)
        local flt, seg_id
        pcall(function() flt = e.get_fluid_filter(i) end)
        pcall(function() seg_id = e.get_fluid_segment_id(i) end)
        if f then
          fl[i] = { name = f.name, amount = MCP.round(f.amount, 2), capacity = cap, temperature = f.temperature and MCP.round(f.temperature, 1), filter = flt, segment_id = seg_id }
        else
          fl[i] = { empty = true, capacity = cap, filter = flt, segment_id = seg_id }
        end
      end
      return fl
    end
  end)
  try("fluid_diagnosis", function()
    local n = e.fluids_count
    if n and n > 0 then
      local st = e.status
      local is_fluid_stalled = (st == defines.entity_status.no_input_fluid or st == defines.entity_status.fluid_ingredient_shortage)
      local is_fluid_infra = (e.type == "boiler" or e.type == "generator" or e.type == "offshore-pump")
      if is_fluid_stalled or is_fluid_infra then
        local _, diag = MCP.read_fluids(e.surface, e.force, e, true)
        if diag and (is_fluid_stalled or (type(diag.blocked_ports) == "table" and #diag.blocked_ports > 0)) then
          return diag
        end
      end
    end
  end)
  try("electric", function()
    if e.type == "electric-pole" then
      local st = e.electric_network_statistics
      local prod, cons = {}, {}
      local function fill(dst, qmap)
        for q, tbl in pairs(qmap or {}) do
          for n, v in pairs(tbl) do
            local k = (q ~= "normal") and (n .. "@" .. q) or n
            dst[k] = (dst[k] or 0) + v
          end
        end
      end
      -- electric stats: input = consumption, output = production
      fill(cons, st.input_quality_counts)
      fill(prod, st.output_quality_counts)
      return { network_id = e.electric_network_id, total_energy_produced_by_entity = prod, total_energy_consumed_by_entity = cons, hint = "use power_networks for watt averages and satisfaction" }
    end
  end)
  try("train", function()
    local t = e.train
    if t then
      local states = MCP.rev(defines.train_state)
      local tout = { id = t.id, state = states[t.state], speed = MCP.round(t.speed, 3), manual_mode = t.manual_mode, station = t.station and t.station.backer_name, cargo = t.get_contents(), fluid = t.get_fluid_contents() }
      pcall(function()
        local sch = t.get_schedule()
        if sch then
          tout.group = sch.group
          local recs = {}
          for _, rec in pairs(sch.get_records() or {}) do
            recs[#recs + 1] = { station = rec.station, temporary = rec.temporary or nil, wait_conditions = rec.wait_conditions and MCP.arr(rec.wait_conditions) or nil }
          end
          tout.schedule = MCP.arr(recs)
          local ints = sch.get_interrupts()
          if ints and #ints > 0 then
            local il = {}
            for _, intr in pairs(ints) do il[#il + 1] = intr.name end
            tout.interrupts = MCP.arr(il)
          end
        end
      end)
      return tout
    end
  end)
  try("trains_count", function() if e.type == "train-stop" then return e.trains_count end end)
  try("trains_limit", function() if e.type == "train-stop" then return e.trains_limit < 4294967295 and e.trains_limit or nil end end)
  try("train_stop_priority", function() if e.type == "train-stop" then return e.train_stop_priority end end)
  try("color", function() if e.type == "train-stop" or e.type == "locomotive" then return e.color end end)
  try("wagon_slot_filters", function()
    if e.type == "cargo-wagon" then
      local inv = e.get_inventory(defines.inventory.cargo_wagon)
      if inv and inv.valid and inv.supports_filters() then
        local out = {}
        for i = 1, #inv do
          local f = MCP.serialize_item_filter(inv.get_filter(i))
          if f and f.name then
            out[#out + 1] = { slot = i, name = f.name, quality = f.quality, comparator = f.comparator }
          end
        end
        if #out > 0 then return MCP.arr(out) end
      end
    end
  end)
  local function wire_connector_label(ent, id, wnames)
    local is_comb = (ent.type == "arithmetic-combinator" or ent.type == "decider-combinator" or ent.type == "selector-combinator")
    if id == defines.wire_connector_id.circuit_red then
      return is_comb and "combinator_input_red" or "circuit_red"
    elseif id == defines.wire_connector_id.circuit_green then
      return is_comb and "combinator_input_green" or "circuit_green"
    elseif id == defines.wire_connector_id.combinator_output_red then
      return "combinator_output_red"
    elseif id == defines.wire_connector_id.combinator_output_green then
      return "combinator_output_green"
    end
    return wnames[id] or tostring(id)
  end
  try("circuit_connected", function()
    local wnames = MCP.rev(defines.wire_connector_id)
    local w = {}
    for id, con in pairs(e.get_wire_connectors(false)) do
      local cname = wire_connector_label(e, id, wnames)
      if con.connection_count > 0 and not cname:find("copper") then
        local targets = {}
        for _, c in pairs(con.connections) do
          targets[#targets + 1] = { entity = c.target.owner.name, unit_number = c.target.owner.unit_number }
        end
        w[cname] = targets
      end
    end
    if next(w) then return w end
  end)
  try("circuit_signals", function()
    local wnames = MCP.rev(defines.wire_connector_id)
    local sig = {}
    local is_comb = (e.type == "arithmetic-combinator" or e.type == "decider-combinator" or e.type == "selector-combinator")
    local cids = is_comb
      and {
        defines.wire_connector_id.combinator_input_red,
        defines.wire_connector_id.combinator_input_green,
        defines.wire_connector_id.combinator_output_red,
        defines.wire_connector_id.combinator_output_green,
      }
      or {
        defines.wire_connector_id.circuit_red,
        defines.wire_connector_id.circuit_green,
      }
    for _, wid in ipairs(cids) do
      local ok_n, net = pcall(function() return e.get_circuit_network(wid) end)
      if ok_n and net and net.signals then
        local wlabel = wire_connector_label(e, wid, wnames)
        for _, s in pairs(net.signals) do
          local row = { signal = s.signal.name, type = s.signal.type or "item", count = s.count, wire = wlabel }
          if s.signal.quality and s.signal.quality ~= "normal" then row.quality = s.signal.quality end
          sig[#sig + 1] = row
        end
      end
    end
    if #sig > 0 then return sig end
  end)
  if e.type == "rocket-silo" then
    try("rocket_silo", function()
      local rs = {
        rocket_parts = e.rocket_parts or 0,
      }
      local sp = prototypes.entity["rocket-silo"]
      if sp and sp.rocket_parts_required then rs.parts_required = sp.rocket_parts_required end
      local st_rev = MCP.rev(defines.rocket_silo_status or {})
      rs.rocket_silo_status = st_rev[e.rocket_silo_status] or tostring(e.rocket_silo_status)
      pcall(function() rs.send_to_orbit_automatically = e.send_to_orbit_automatically end)
      pcall(function() rs.use_transitional_requests = e.use_transitional_requests end)
      pcall(function()
        local rinv = e.get_inventory(defines.inventory.rocket_silo_rocket)
        if rinv and rinv.valid then rs.rocket_cargo = MCP.contents(rinv) end
      end)
      return rs
    end)
  end
  try("control_behavior", function()
    local cb = e.get_control_behavior()
    if not cb then return nil end
    local info = {}
    pcall(function() info.circuit_enable_disable = cb.circuit_enable_disable end)
    pcall(function()
      local cc = cb.circuit_condition
      if cc and cc.first_signal then info.circuit_condition = MCP.S(cc, 4) end
    end)
    pcall(function() info.connect_to_logistic_network = cb.connect_to_logistic_network end)
    pcall(function()
      local lc = cb.logistic_condition
      if lc and lc.first_signal then info.logistic_condition = MCP.S(lc, 4) end
    end)
    pcall(function() info.read_contents = cb.read_contents end)
    pcall(function() info.circuit_read_hand_contents = cb.circuit_read_hand_contents end)
    if e.type == "assembling-machine" then
      for _, k in ipairs({ "circuit_set_recipe", "circuit_read_contents", "include_in_crafting", "circuit_read_ingredients", "circuit_read_recipe_finished", "circuit_read_working" }) do
        pcall(function() info[k] = cb[k] end)
      end
      for _, sk in ipairs({ "circuit_recipe_finished_signal", "circuit_working_signal" }) do
        pcall(function()
          local sv = cb[sk]
          if sv then info[sk] = MCP.S(sv, 3) end
        end)
      end
    elseif e.type == "constant-combinator" then
      pcall(function() info.enabled = cb.enabled end)
      pcall(function()
        local secs = {}
        for i = 1, (cb.sections_count or 0) do
          local sec = cb.get_section(i)
          if sec then
            local fl = {}
            for _, f in ipairs(sec.filters or {}) do
              if f and f.value then
                fl[#fl + 1] = { value = MCP.S(f.value, 3), min = f.min }
              end
            end
            secs[#secs + 1] = { index = i, group = sec.group, active = sec.active, filters = MCP.arr(fl) }
          end
        end
        info.sections = MCP.arr(secs)
      end)
    elseif e.type == "arithmetic-combinator" or e.type == "decider-combinator" or e.type == "selector-combinator" then
      pcall(function() info.parameters = MCP.S(cb.parameters, 5) end)
    elseif e.type == "roboport" then
      pcall(function() info.read_robot_stats = cb.read_robot_stats end)
      pcall(function() info.read_logistics = cb.read_logistics end)
      pcall(function() info.read_items_mode = cb.read_items_mode end)
      for _, sk in ipairs({
        "available_logistic_output_signal",
        "total_logistic_output_signal",
        "available_construction_output_signal",
        "total_construction_output_signal",
        "roboport_count_output_signal",
      }) do
        pcall(function()
          local sv = cb[sk]
          if sv then info[sk] = MCP.S(sv, 3) end
        end)
      end
    elseif e.type == "train-stop" then
      for _, k in ipairs({ "send_to_train", "read_from_train", "read_stopped_train", "set_trains_limit", "read_trains_count", "set_priority" }) do
        pcall(function() info[k] = cb[k] end)
      end
      for _, sk in ipairs({ "trains_limit_signal", "trains_count_signal", "stopped_train_signal", "priority_signal" }) do
        pcall(function()
          local sv = cb[sk]
          if sv then info[sk] = MCP.S(sv, 3) end
        end)
      end
    end
    if next(info) then return info end
  end)
  try("item_requests", function()
    local p = e.item_request_proxy
    if p then return MCP.S(p.item_requests) end
  end)
  try("to_be_deconstructed", function() return e.to_be_deconstructed() or nil end)
  try("to_be_upgraded", function() return e.to_be_upgraded() or nil end)
  try("tags", function() return e.tags end)
  return r
end

local function inspect_one(spec, default_allow_missing, is_batch, draw_fx, unit_cache)
  local eff_args = {
    surface = spec.surface ~= nil and spec.surface or args.surface,
    force = spec.force ~= nil and spec.force or args.force,
    player = spec.player ~= nil and spec.player or args.player,
    _fair_play = args._fair_play,
  }
  local allow_missing = (spec.allow_missing ~= nil) and (spec.allow_missing == true) or default_allow_missing
  local e
  if spec.unit_number then
    e = game.get_entity_by_unit_number(spec.unit_number)
    if not e then
      -- Some prototypes (e.g. transport-belt, chest) lack the get-by-unit-number index flag:
      -- check bounded area first (supporting both `position` and flat `x`/`y`), then cached force index.
      -- NEVER run an unbounded `force = nil` full-map scan (which enumerates 100k+ trees/ores/biters and spikes >1000ms!).
      local force = MCP.force(eff_args)
      local hint_pos = spec.position or (spec.x ~= nil and spec.y ~= nil and { x = spec.x, y = spec.y } or nil)
      local area = hint_pos and MCP.area({ position = hint_pos, radius = spec.radius or 8, surface = eff_args.surface }, 8) or nil
      local def_surf = MCP.surface(eff_args)
      local surfaces = { def_surf }
      if not eff_args.surface then
        for _, s in pairs(game.surfaces) do
          if s.index ~= def_surf.index then surfaces[#surfaces + 1] = s end
        end
      end
      local function scan(s, f_override)
        -- Use shared per-(surface, force) unit_number hash map when scanning an unbounded force in batch mode
        if unit_cache and not area and not spec.name and f_override ~= nil then
          local ckey = tostring(s.index) .. ":" .. tostring(f_override.name or f_override)
          local map = unit_cache[ckey]
          if map == nil then
            if s.count_entities_filtered({ force = f_override }) > 100000 then
              unit_cache[ckey] = "too_large"
              return "too_large"
            end
            map = {}
            local ents = s.find_entities_filtered({ force = f_override })
            for i = 1, #ents do
              local un = ents[i].unit_number
              if un then map[un] = ents[i] end
            end
            unit_cache[ckey] = map
          end
          if map == "too_large" then return "too_large" end
          return map[spec.unit_number]
        end
        local flt = { name = spec.name, area = area, force = f_override }
        if not area and not spec.name and s.count_entities_filtered(flt) > 100000 then
          return "too_large"
        end
        local ents = s.find_entities_filtered(flt)
        for i = 1, #ents do
          if ents[i].unit_number == spec.unit_number then return ents[i] end
        end
        return nil
      end
      local hit_cap = false
      for _, s in ipairs(surfaces) do
        local r = scan(s, force)
        if r == "too_large" then hit_cap = true
        elseif r then e = r break end
      end
      if not e and not hit_cap then
        if area or spec.name then
          for _, s in ipairs(surfaces) do
            local r = scan(s, nil)
            if r == "too_large" then hit_cap = true
            elseif r then e = r break end
          end
        else
          -- Bounded neutral-only check (e.g. crash-site chests / corpses); skips trees, resources, rocks & biters!
          for _, s in ipairs(surfaces) do
            local nflt = {
              force = "neutral",
              type = { "container", "character-corpse", "cargo-pod", "simple-entity-with-owner", "simple-entity-with-force" },
            }
            if s.count_entities_filtered(nflt) <= 5000 then
              local ents = s.find_entities_filtered(nflt)
              for i = 1, #ents do
                if ents[i].unit_number == spec.unit_number then e = ents[i] break end
              end
              if e then break end
            end
          end
        end
      end
      if not e and hit_cap then
        if allow_missing then
          return {
            ok = false,
            found = false,
            error = "surface_too_large_for_unit_scan",
            reason = "surface_too_large_for_unit_scan",
            unit_number = spec.unit_number,
            name = spec.name,
          }, false
        end
        MCP.err("entity unit_number " .. tostring(spec.unit_number) .. " not directly indexed and surface has >100k entities; pass x, y (and surface) from find_entities to locate it instantly")
      end
    end
  else
    local surface = MCP.surface(eff_args)
    local pos = spec.position or (spec.x ~= nil and spec.y ~= nil and { x = spec.x, y = spec.y } or nil)
    if not pos or pos.x == nil or pos.y == nil then MCP.err("give unit_number or position (x, y)") end
    local found = surface.find_entities_filtered({ position = pos, radius = spec.radius or 0.5, name = spec.name, limit = 8 })
    local best, bd
    for _, f in pairs(found) do
      local d = (f.position.x - pos.x) ^ 2 + (f.position.y - pos.y) ^ 2
      if f.type ~= "resource" and (not bd or d < bd) then best, bd = f, d end
    end
    e = best or found[1]
  end

  if not e or not e.valid then
    if allow_missing then
      local pos = spec.position or (spec.x ~= nil and spec.y ~= nil and { x = spec.x, y = spec.y } or nil)
      local ghost_at_pos, remnant_at_pos = nil, nil
      if pos and pos.x ~= nil and pos.y ~= nil then
        pcall(function()
          local surf = MCP.surface(eff_args)
          local f = MCP.force(eff_args)
          if not args._fair_play or MCP.is_charted(surf, f, pos.x, pos.y) then
            local near = surf.find_entities_filtered({ position = pos, radius = spec.radius or 0.75, type = { "entity-ghost", "corpse" }, limit = 4 })
            for _, ne in ipairs(near) do
              if ne.valid then
                if not ghost_at_pos and ne.type == "entity-ghost" and ne.force == f then
                  ghost_at_pos = { ghost_name = ne.ghost_name, position = MCP.P(ne.position) }
                elseif not remnant_at_pos and ne.type == "corpse" and type(ne.name) == "string" and ne.name:sub(-9) == "-remnants" then
                  remnant_at_pos = { name = ne.name, entity_guess = ne.name:sub(1, #ne.name - 9), position = MCP.P(ne.position) }
                end
              end
            end
          end
        end)
      end
      return {
        ok = false,
        found = false,
        error = "entity_not_found",
        reason = "not_found",
        unit_number = spec.unit_number,
        name = spec.name,
        position = pos and MCP.P(pos) or nil,
        ghost_at_position = ghost_at_pos,
        remnant_at_position = remnant_at_pos,
      }, false
    end
    MCP.err("entity not found")
  end

  if args._fair_play then
    local f = MCP.force(eff_args)
    if not MCP.can_see(e.surface, f, e) then
      if is_batch and allow_missing then
        local pos = spec.position or (spec.x ~= nil and spec.y ~= nil and { x = spec.x, y = spec.y } or nil)
        return {
          found = false,
          reason = "fog_of_war",
          unit_number = spec.unit_number,
          name = spec.name,
          position = pos and MCP.P(pos) or nil,
        }, false
      end
      MCP.err("entity is in unexplored territory / fog of war (fair-play mode)")
    end
  end

  if draw_fx then
    MCP.fx_clear_group("inspect_entity")
    MCP.fx_entity(e.surface, MCP.force(eff_args), e, "[AI] 检查: " .. MCP.cn_name(e.name), { r = 0.35, g = 0.9, b = 1.0, a = 0.96 }, 120, nil, "inspect_entity")
  end

  local r = serialize_entity(e, spec)
  if is_batch then
    r.found = true
  end
  return r, true
end

if type(args.targets) == "table" then
  local targets = args.targets
  if #targets == 0 then MCP.err("targets array cannot be empty") end
  if #targets > 128 then MCP.err("maximum 128 targets per inspect_entity call") end
  local default_allow_missing = (args.allow_missing ~= false)
  local unit_cache = {}
  local results = {}
  local found_n, missing_n, fx_drawn = 0, 0, 0
  for i = 1, #targets do
    local t = targets[i]
    if type(t) ~= "table" then MCP.err("each target must be an object") end
    local res, ok = inspect_one(t, default_allow_missing, true, args._stream_fx and fx_drawn < 4, unit_cache)
    res.index = i - 1
    if ok then
      found_n = found_n + 1
      if args._stream_fx and fx_drawn < 4 then fx_drawn = fx_drawn + 1 end
    else
      missing_n = missing_n + 1
    end
    results[#results + 1] = res
  end
  local stale_hint = nil
  if missing_n > 0 and (found_n == 0 or missing_n >= found_n) then
    stale_hint = string.format(
      "STALE_TARGETS (%d/%d not found): these coordinates or unit_numbers no longer match live entities (deconstructed, destroyed, or still ghosts — check ghost_at_position/remnant_at_position). Refresh ONCE with find_entities(area=...) instead of re-probing empty coordinates!",
      missing_n, #results
    )
  end
  return {
    count = #results,
    found_count = found_n,
    missing_count = missing_n,
    stale_targets_hint = stale_hint,
    results = MCP.arr(results),
  }
end

local single_res = inspect_one(args, args.allow_missing ~= false, false, args._stream_fx, nil)
return single_res
