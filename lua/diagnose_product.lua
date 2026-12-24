-- diagnose_product: End-to-end zero-cheat supply-chain root-cause bottleneck tracer.
-- Given a target product (e.g. "automation-science-pack", "chemical-science-pack", "processing-unit"),
-- recursively traces live own-force producers -> missing ingredients -> contaminated belts / jammed inserters /
-- fluid shortages / unpowered machines -> upstream producers to pinpoint the #1 root bottleneck in 1 tick!
local surface = MCP.surface(args)
local force = MCP.force(args)
local fair = args._fair_play == true

local target_item = args.item or args.product or args.name
if type(target_item) ~= "string" or target_item == "" then
  MCP.err("diagnose_product requires `item` (or `product`), e.g. 'chemical-science-pack'")
end
local max_depth = math.max(1, math.min(6, math.floor(tonumber(args.max_depth) or 4)))

local istats = force.get_item_production_statistics(surface)
local fstats = force.get_fluid_production_statistics(surface)
local p1m = defines.flow_precision_index.one_minute

local function rate_1m(name)
  local prod, cons = 0, 0
  if prototypes.item[name] and istats then
    pcall(function()
      prod = istats.get_flow_count({ name = { name = name, quality = "normal" }, category = "input", precision_index = p1m, count = false }) or 0
      cons = istats.get_flow_count({ name = { name = name, quality = "normal" }, category = "output", precision_index = p1m, count = false }) or 0
    end)
  elseif prototypes.fluid[name] and fstats then
    pcall(function()
      prod = fstats.get_flow_count({ name = name, category = "input", precision_index = p1m, count = false }) or 0
      cons = fstats.get_flow_count({ name = name, category = "output", precision_index = p1m, count = false }) or 0
    end)
  end
  return MCP.round(prod, 2), MCP.round(cons, 2)
end

-- Index all own-force producers on surface in one fast scan
local all_machines = surface.find_entities_filtered({
  force = force,
  type = { "assembling-machine", "furnace", "mining-drill", "offshore-pump", "rocket-silo" },
})

local producers_of = {}
local function add_prod(pname, e)
  local list = producers_of[pname]
  if not list then list = {}; producers_of[pname] = list end
  list[#list + 1] = e
end

for _, e in ipairs(all_machines) do
  if e.valid and (not fair or MCP.can_see(surface, force, e)) then
    if e.type == "mining-drill" then
      pcall(function()
        local mt = e.mining_target
        if mt and mt.valid then
          local mp = mt.prototype and mt.prototype.mineable_properties
          if mp and mp.products then
            for _, pr in ipairs(mp.products) do
              if pr.name then add_prod(pr.name, e) end
            end
          else
            add_prod(mt.name, e)
          end
        end
      end)
    elseif e.type == "offshore-pump" then
      add_prod("water", e)
    else
      pcall(function()
        local rec = e.get_recipe()
        if not rec and e.type == "furnace" then rec = e.previous_recipe end
        if rec and rec.products then
          for _, pr in ipairs(rec.products) do
            if pr.name then add_prod(pr.name, e) end
          end
        end
      end)
    end
  end
end

local visited = {}
local chain = {}
local root_cause = nil

local function analyze(item_name, depth)
  if depth > max_depth or visited[item_name] then return end
  visited[item_name] = true

  local prod, cons = rate_1m(item_name)
  local list = producers_of[item_name] or {}
  local working, stalled = 0, 0
  local by_status = {}
  local missing_ing_counts = {}
  local contam_samples = {}
  local fluid_samples = {}
  local power_samples = {}
  local fuel_samples = {}
  local overlapping_samples = {}

  for _, e in ipairs(list) do
    local st = e.status
    local is_ok = (st == defines.entity_status.working or st == defines.entity_status.normal)
    if is_ok then
      working = working + 1
    else
      stalled = stalled + 1
      local sname = MCP.status_name(e) or tostring(st)
      by_status[sname] = (by_status[sname] or 0) + 1

      if sname == "no_power" or sname == "low_power" then
        if #power_samples < 3 then
          power_samples[#power_samples + 1] = { unit_number = e.unit_number, name = e.name, position = MCP.P(e.position), status = sname }
        end
      elseif sname == "no_fuel" then
        if #fuel_samples < 3 then
          fuel_samples[#fuel_samples + 1] = { unit_number = e.unit_number, name = e.name, position = MCP.P(e.position) }
        end
      elseif sname == "no_input_fluid" or sname == "fluid_ingredient_shortage" then
        if #fluid_samples < 3 then
          local _, fd = MCP.read_fluids(surface, force, e, true)
          fluid_samples[#fluid_samples + 1] = { unit_number = e.unit_number, name = e.name, position = MCP.P(e.position), status = sname, fluid_diagnosis = fd }
          if fd and type(fd.missing_fluids) == "table" then
            for _, mf in ipairs(fd.missing_fluids) do
              missing_ing_counts[mf] = (missing_ing_counts[mf] or 0) + 1
            end
          end
        end
      elseif sname == "item_ingredient_shortage" or sname == "no_ingredients" then
        local sd = MCP.diagnose_starved_machine(surface, force, e, #contam_samples < 2)
        if sd then
          if type(sd.missing_ingredients) == "table" then
            for _, mi in ipairs(sd.missing_ingredients) do
              missing_ing_counts[mi] = (missing_ing_counts[mi] or 0) + 1
            end
          end
          if sd.contaminated_belts and #contam_samples < 3 then
            for _, cb in ipairs(sd.contaminated_belts) do
              contam_samples[#contam_samples + 1] = cb
            end
          end
        end
        -- Check for stacked/overlapping entities stealing inserters
        if #overlapping_samples < 2 then
          pcall(function()
            local co = surface.find_entities_filtered({ force = force, position = e.position, radius = 0.25 })
            for _, oe in ipairs(co) do
              if oe.valid and oe ~= e and oe.type ~= "entity-ghost" and oe.type ~= "character" and oe.unit_number then
                overlapping_samples[#overlapping_samples + 1] = {
                  position = MCP.P(e.position),
                  entities = MCP.arr({ { unit_number = e.unit_number, name = e.name }, { unit_number = oe.unit_number, name = oe.name } }),
                }
                break
              end
            end
          end)
        end
      end
    end
  end

  local sorted_missing = {}
  for iname, cnt in pairs(missing_ing_counts) do
    sorted_missing[#sorted_missing + 1] = { item = iname, starved_machines = cnt }
  end
  table.sort(sorted_missing, function(a, b)
    if a.starved_machines ~= b.starved_machines then return a.starved_machines > b.starved_machines end
    return a.item < b.item
  end)

  local backed_sample = nil
  for _, e in ipairs(list) do
    local st = e.status
    if st == defines.entity_status.full_output or st == defines.entity_status.not_enough_space_in_output or st == defines.entity_status.waiting_for_space_in_destination then
      backed_sample = e
      break
    end
  end
  local node_output_blockage = (depth == 1 and backed_sample) and MCP.inspect_output_blockage(surface, force, backed_sample, item_name, 96) or nil

  local node = {
    depth = depth,
    item = item_name,
    produced_per_min = prod,
    consumed_per_min = cons,
    machines_total = #list,
    machines_working = working,
    machines_stalled = stalled,
    stalled_by_status = next(by_status) and by_status or nil,
    missing_ingredients = (#sorted_missing > 0) and MCP.arr(sorted_missing) or nil,
    contaminated_belts = (#contam_samples > 0) and MCP.arr(contam_samples) or nil,
    output_blockage = node_output_blockage,
    fluid_issues = (#fluid_samples > 0) and MCP.arr(fluid_samples) or nil,
    power_issues = (#power_samples > 0) and MCP.arr(power_samples) or nil,
    fuel_issues = (#fuel_samples > 0) and MCP.arr(fuel_samples) or nil,
    overlapping_entities = (#overlapping_samples > 0) and MCP.arr(overlapping_samples) or nil,
  }
  chain[#chain + 1] = node

  -- Determine if we hit a concrete physical root cause at this layer
  if #list == 0 then
    if not root_cause then
      root_cause = {
        kind = "no_producers_built",
        item = item_name,
        summary = string.format("No machines on %s are currently producing '%s' (0/min) — build a production line or mining outpost for '%s'.", surface.name, item_name, item_name),
      }
    end
    return
  end
  if #overlapping_samples > 0 and not root_cause then
    root_cause = {
      kind = "overlapping_entities",
      item = item_name,
      sample = overlapping_samples[1],
      summary = string.format("Stacked duplicate entities producing '%s' at (%.1f, %.1f) — remove duplicate via ai_mine(unit_number=...).", item_name, overlapping_samples[1].position.x, overlapping_samples[1].position.y),
    }
    return
  end
  if #contam_samples > 0 and not root_cause then
    root_cause = {
      kind = "belt_contamination",
      item = item_name,
      sample = contam_samples[1],
      summary = string.format("Input belt feeding '%s' is contaminated (see contaminated_belts & upstream_sources) — remove source and flush belt with ai_transfer(types=['transport-belt'], items=[...]).", item_name),
    }
    return
  end
  if #power_samples > 0 and not root_cause then
    root_cause = {
      kind = "no_power",
      item = item_name,
      sample = power_samples[1],
      summary = string.format("'%s' producer(s) have no_power at (%.1f, %.1f) — run plan_pole_route(only_unpowered=true) and place poles.", item_name, power_samples[1].position.x, power_samples[1].position.y),
    }
    return
  end
  if #fuel_samples > 0 and not root_cause then
    root_cause = {
      kind = "no_fuel",
      item = item_name,
      sample = fuel_samples[1],
      summary = string.format("'%s' burner/furnace(s) are out of fuel at (%.1f, %.1f) — restore coal belt or refuel via ai_transfer.", item_name, fuel_samples[1].position.x, fuel_samples[1].position.y),
    }
    return
  end
  if #fluid_samples > 0 and fluid_samples[1].fluid_diagnosis and fluid_samples[1].fluid_diagnosis.likely_cause == "disconnected_no_pipe_attached" and not root_cause then
    root_cause = {
      kind = "disconnected_pipe",
      item = item_name,
      sample = fluid_samples[1],
      summary = string.format("'%s' producer at (%.1f, %.1f) has disconnected fluid pipe — connect via plan_pipe_route.", item_name, fluid_samples[1].position.x, fluid_samples[1].position.y),
    }
    return
  end

  -- Otherwise recurse into top 2 missing upstream ingredients!
  if #sorted_missing > 0 then
    for i = 1, math.min(#sorted_missing, 2) do
      analyze(sorted_missing[i].item, depth + 1)
    end
  elseif stalled > 0 and (by_status["full_output"] or 0) + (by_status["not_enough_space_in_output"] or 0) + (by_status["waiting_for_space_in_destination"] or 0) == stalled then
    if not root_cause then
      -- Trace the backed-up producer's output belt downstream & check consumer input belts (universal!)
      local blk = node_output_blockage or (backed_sample and MCP.inspect_output_blockage(surface, force, backed_sample, item_name, 96) or nil)
      local consumer_contam = nil
      pcall(function()
        local ip = prototypes.item[item_name]
        if ip and ip.type == "tool" then
          local labs = surface.find_entities_filtered({ force = force, type = "lab" })
          local found_c = {}
          for _, lb in ipairs(labs) do
            if lb.valid and lb.status == defines.entity_status.missing_science_packs then
              local sd = MCP.diagnose_starved_machine(surface, force, lb, #found_c < 2)
              if sd and sd.contaminated_belts then
                for _, cb in ipairs(sd.contaminated_belts) do
                  found_c[#found_c + 1] = cb
                  if #found_c >= 4 then break end
                end
              end
              if #found_c >= 4 then break end
            end
          end
          if #found_c > 0 then consumer_contam = MCP.arr(found_c) end
        end
      end)
      root_cause = {
        kind = (consumer_contam or (blk and blk.jammed_output_inserter)) and "delivery_deadlock" or "output_backed_up",
        item = item_name,
        output_blockage = blk,
        consumer_contaminated_belts = consumer_contam,
        summary = consumer_contam
          and string.format("Delivery deadlock: all %d stalled '%s' producers are output-backed-up while downstream consumer belts are contaminated by foreign items — flush foreign items with ai_flush_belt and remove upstream source!", stalled, item_name)
          or string.format("All %d stalled '%s' producers are output-backed-up (full_output / waiting_for_space) — inspect output_blockage (downstream terminals/jams/unpaired undergrounds).", stalled, item_name),
      }
    end
  elseif working > 0 and cons > prod * 1.05 and not root_cause then
    root_cause = {
      kind = "insufficient_capacity",
      item = item_name,
      summary = string.format("'%s' producers are working (%d/%d) but under-sized (prod %.1f/m < cons %.1f/m) — add more machines or upgrade to faster tier via ai_order_upgrade / ai_place(replace_existing=true).", item_name, working, #list, prod, cons),
    }
  end
end

analyze(target_item, 1)

if not root_cause then
  local first = chain[1]
  root_cause = {
    kind = "healthy_or_demand_limited",
    item = target_item,
    summary = string.format("'%s' chain has no hard stall (%d/%d machines working, prod %.1f/m, cons %.1f/m).", target_item, first and first.machines_working or 0, first and first.machines_total or 0, first and first.produced_per_min or 0, first and first.consumed_per_min or 0),
  }
end

return {
  ok = true,
  surface = surface.name,
  item = target_item,
  root_cause = root_cause,
  causal_chain = MCP.arr(chain),
}
