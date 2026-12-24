-- production_stats: item/fluid production & consumption (quality-aware) for a force on a surface
local force = MCP.force(args)
local surface = MCP.surface(args)
local pidx = defines.flow_precision_index
local precision = pidx[args.precision or "one_minute"] or pidx.one_minute

local name_filter
if args.names then
  name_filter = {}
  for _, n in pairs(args.names) do name_filter[n] = true end
end

local function collect_items(stats)
  local rows = {}
  local seen = {}
  local iq = stats.input_quality_counts or {}
  local oq = stats.output_quality_counts or {}
  for q, tbl in pairs(iq) do
    seen[q] = seen[q] or {}
    for n, _ in pairs(tbl) do seen[q][n] = true end
  end
  for q, tbl in pairs(oq) do
    seen[q] = seen[q] or {}
    for n, _ in pairs(tbl) do seen[q][n] = true end
  end
  for q, tbl in pairs(seen) do
    for n, _ in pairs(tbl) do
      local key = (q ~= "normal") and (n .. "@" .. q) or n
      if not name_filter or name_filter[n] or name_filter[key] then
        -- count=false returns Factorio's exact per-minute rate over the window
        local prod = stats.get_flow_count({ name = { name = n, quality = q }, category = "input", precision_index = precision, count = false })
        local cons = stats.get_flow_count({ name = { name = n, quality = q }, category = "output", precision_index = precision, count = false })
        local row = {
          name = n,
          produced_per_min = MCP.round(prod, 2),
          consumed_per_min = MCP.round(cons, 2),
          net_per_min = MCP.round(prod - cons, 2),
          produced_total = (iq[q] and iq[q][n]) or 0,
          consumed_total = (oq[q] and oq[q][n]) or 0,
        }
        if q ~= "normal" then row.quality = q end
        rows[#rows + 1] = row
      end
    end
  end
  local sort_key = args.sort or "produced_per_min"
  if sort_key == "deficit" then
    table.sort(rows, function(a, b) return (a.net_per_min or 0) < (b.net_per_min or 0) end)
  else
    table.sort(rows, function(a, b) return (a[sort_key] or 0) > (b[sort_key] or 0) end)
  end
  local limit = args.limit or 40
  local out = {}
  for i = 1, math.min(limit, #rows) do out[i] = rows[i] end
  return MCP.arr(out), #rows
end

local function collect_fluids(stats)
  local rows = {}
  local names = {}
  for n, _ in pairs(stats.input_counts) do names[n] = true end
  for n, _ in pairs(stats.output_counts) do names[n] = true end
  for n, _ in pairs(names) do
    if not name_filter or name_filter[n] then
      local prod = stats.get_flow_count({ name = n, category = "input", precision_index = precision, count = false })
      local cons = stats.get_flow_count({ name = n, category = "output", precision_index = precision, count = false })
      rows[#rows + 1] = {
        name = n,
        produced_per_min = MCP.round(prod, 2),
        consumed_per_min = MCP.round(cons, 2),
        net_per_min = MCP.round(prod - cons, 2),
        produced_total = stats.input_counts[n] or 0,
        consumed_total = stats.output_counts[n] or 0,
      }
    end
  end
  local sort_key = args.sort or "produced_per_min"
  if sort_key == "deficit" then
    table.sort(rows, function(a, b) return (a.net_per_min or 0) < (b.net_per_min or 0) end)
  else
    table.sort(rows, function(a, b) return (a[sort_key] or 0) > (b[sort_key] or 0) end)
  end
  local limit = args.limit or 40
  local out = {}
  for i = 1, math.min(limit, #rows) do out[i] = rows[i] end
  return MCP.arr(out), #rows
end

local function top_map(qcounts, limit)
  local list = {}
  for q, tbl in pairs(qcounts or {}) do
    for n, v in pairs(tbl) do
      local k = (q ~= "normal") and (n .. "@" .. q) or n
      list[#list + 1] = { k, v }
    end
  end
  table.sort(list, function(a, b) return a[2] > b[2] end)
  local out = {}
  for i = 1, math.min(#list, limit or 50) do out[list[i][1]] = list[i][2] end
  return out
end

local r = { force = force.name, surface = surface.name, window = args.precision or "one_minute" }
local items, ni = collect_items(force.get_item_production_statistics(surface))
local fluids, nf = collect_fluids(force.get_fluid_production_statistics(surface))
r.items, r.item_count = items, ni
r.fluids, r.fluid_count = fluids, nf

-- Lightweight continuous-optimization signals: flag active supply deficits (with P0 boiler-fuel prioritization) and unused/backed-up lines
local deficits = {}
local boiler_fuel_deficits = {}
local backed_up_fuel_jitter = {}
local unused_outputs = {}
pcall(function()
  local boiler_fuels = {}
  local boiler_cnt = 0
  local boilers_no_fuel = 0
  pcall(function()
    local boilers = surface.find_entities_filtered({ force = force, type = "boiler" })
    boiler_cnt = #boilers
    for _, b in ipairs(boilers) do
      if b.valid then
        local st = MCP.status_name(b)
        if st == "no_fuel" then boilers_no_fuel = boilers_no_fuel + 1 end
        if b.burner then
          local cb = b.burner.currently_burning
          if cb and cb.name and cb.name.name then boiler_fuels[cb.name.name] = true end
          local finv = b.get_fuel_inventory()
          if finv and finv.valid then
            for _, it in pairs(finv.get_contents()) do
              if it and it.name then boiler_fuels[it.name] = true end
            end
          end
        end
      end
    end
    if boiler_cnt > 0 and next(boiler_fuels) == nil then boiler_fuels["coal"] = true end
  end)

  -- Check whether boiler-fuel producers (e.g. coal drills or solid-fuel plants) are actually backed up
  -- (waiting_for_space_in_destination / full_output) so short-window jitter on a full belt never triggers a false P0 blackout panic!
  local fuel_producer_stats = {}
  pcall(function()
    if next(boiler_fuels) ~= nil then
      local drills = surface.find_entities_filtered({ force = force, type = "mining-drill" })
      for _, d in ipairs(drills) do
        if d.valid then
          local st = MCP.status_name(d)
          if st ~= "no_minable_resources" then
            local mt = d.mining_target
            local fname = mt and mt.valid and mt.name or nil
            if fname and boiler_fuels[fname] then
              local rec = fuel_producer_stats[fname] or { active = 0, backed_up = 0, working = 0 }
              rec.active = rec.active + 1
              if st == "waiting_for_space_in_destination" or st == "full_output" then
                rec.backed_up = rec.backed_up + 1
              elseif st == "working" then
                rec.working = rec.working + 1
              end
              fuel_producer_stats[fname] = rec
            end
          end
        end
      end
      local plants = surface.find_entities_filtered({ force = force, type = "assembling-machine" })
      for _, m in ipairs(plants) do
        if m.valid then
          local r_ok, r_ent = pcall(function() return m.get_recipe() end)
          if r_ok and r_ent and r_ent.products then
            for _, pr in ipairs(r_ent.products) do
              if pr.name and boiler_fuels[pr.name] then
                local st = MCP.status_name(m)
                local rec = fuel_producer_stats[pr.name] or { active = 0, backed_up = 0, working = 0 }
                rec.active = rec.active + 1
                if st == "full_output" or st == "waiting_for_space_in_destination" then
                  rec.backed_up = rec.backed_up + 1
                elseif st == "working" then
                  rec.working = rec.working + 1
                end
                fuel_producer_stats[pr.name] = rec
                break
              end
            end
          end
        end
      end
    end
  end)

  local function scan_rows(rows)
    if type(rows) ~= "table" then return end
    for i = 1, #rows do
      local row = rows[i]
      if type(row) == "table" then
        local p = tonumber(row.produced_per_min) or 0
        local c = tonumber(row.consumed_per_min) or 0
        local is_bf = (boiler_fuels[row.name] == true)
        if is_bf and c >= 10 and p < c * 0.98 then
          local fps = fuel_producer_stats[row.name]
          local mostly_backed_up = fps and fps.active > 0 and (fps.backed_up * 2 >= fps.active)
          if boilers_no_fuel == 0 and mostly_backed_up and p >= c * 0.85 then
            backed_up_fuel_jitter[#backed_up_fuel_jitter + 1] = {
              name = row.name,
              produced_per_min = p,
              consumed_per_min = c,
              delta_per_min = MCP.round(p - c, 2),
              active_producers = fps.active,
              backed_up_producers = fps.backed_up,
              boilers_no_fuel = 0,
              status = "backed_up_buffer_jitter",
              note = "Output belt is full (majority of fuel producers waiting_for_space) and 0 boilers lack fuel; short-window prod < cons is normal buffer jitter, NOT a blackout risk.",
            }
          else
            local entry = {
              name = row.name,
              produced_per_min = p,
              consumed_per_min = c,
              deficit_per_min = MCP.round(c - p, 2),
              is_boiler_fuel = true,
              boilers_no_fuel = boilers_no_fuel,
              active_producers = fps and fps.active or nil,
              backed_up_producers = fps and fps.backed_up or nil,
              priority = "P0",
            }
            boiler_fuel_deficits[#boiler_fuel_deficits + 1] = entry
            deficits[#deficits + 1] = entry
          end
        elseif (c >= 5 and c > p * 1.05) or (c >= 2 and c > p * 1.15) then
          deficits[#deficits + 1] = {
            name = row.name,
            produced_per_min = p,
            consumed_per_min = c,
            deficit_per_min = MCP.round(c - p, 2),
          }
        elseif p >= 5 and c == 0 and row.name ~= "science" then
          unused_outputs[#unused_outputs + 1] = {
            name = row.name,
            produced_per_min = p,
          }
        end
      end
    end
  end
  scan_rows(items)
  scan_rows(fluids)
  table.sort(deficits, function(a, b)
    if (a.is_boiler_fuel == true) ~= (b.is_boiler_fuel == true) then
      return a.is_boiler_fuel == true
    end
    return a.deficit_per_min > b.deficit_per_min
  end)
  table.sort(unused_outputs, function(a, b) return a.produced_per_min > b.produced_per_min end)
  local top_def, top_un = {}, {}
  for i = 1, math.min(#deficits, 5) do top_def[i] = deficits[i] end
  for i = 1, math.min(#unused_outputs, 5) do top_un[i] = unused_outputs[i] end
  if #top_def > 0 or #top_un > 0 or #backed_up_fuel_jitter > 0 then
    r.optimization_signals = {
      boiler_fuel_deficits = (#boiler_fuel_deficits > 0) and MCP.arr(boiler_fuel_deficits) or nil,
      backed_up_fuel_jitter = (#backed_up_fuel_jitter > 0) and MCP.arr(backed_up_fuel_jitter) or nil,
      deficits = (#top_def > 0) and MCP.arr(top_def) or nil,
      zero_consumption_products = (#top_un > 0) and MCP.arr(top_un) or nil,
    }
    if #boiler_fuel_deficits > 0 then
      local bf = boiler_fuel_deficits[1]
      r.action_nudge = string.format(
        "CRITICAL BOILER FUEL DEFICIT [P0]: %s (-%.1f/m, prod %.1f/m < cons %.1f/m across %d boiler(s)) -> expand %s mining immediately before blackout!",
        bf.name, bf.deficit_per_min, bf.produced_per_min, bf.consumed_per_min, boiler_cnt, bf.name
      )
    elseif #top_def > 0 then
      local parts = {}
      for i = 1, math.min(#top_def, 3) do
        parts[#parts + 1] = string.format("%s (-%.1f/m)", top_def[i].name, top_def[i].deficit_per_min)
      end
      r.action_nudge = "SUPPLY DEFICIT: " .. table.concat(parts, ", ") .. " -> expand upstream production immediately instead of idling/sleeping."
    elseif #top_un > 0 then
      r.action_nudge = string.format("ZERO-CONSUMPTION OUTPUT: %s (%.1f/m produced, 0 consumed) -> verify downstream belt/inserter/filter connection instead of idling.", top_un[1].name, top_un[1].produced_per_min)
    end
  end
end)

if args.include_kills then
  pcall(function()
    local k = force.get_kill_count_statistics(surface)
    if k then
      r.kills = top_map(k.input_quality_counts, args.limit or 50)
      r.losses = top_map(k.output_quality_counts, args.limit or 50)
      local k_rates, l_rates = {}, {}
      for q, tbl in pairs(k.input_quality_counts or {}) do
        for n, _ in pairs(tbl) do
          local v = k.get_flow_count({ name = { name = n, quality = q }, category = "input", precision_index = precision, count = false }) or 0
          if v > 0 then
            local key = (q ~= "normal") and (n .. "@" .. q) or n
            k_rates[key] = MCP.round(v, 2)
          end
        end
      end
      for q, tbl in pairs(k.output_quality_counts or {}) do
        for n, _ in pairs(tbl) do
          local v = k.get_flow_count({ name = { name = n, quality = q }, category = "output", precision_index = precision, count = false }) or 0
          if v > 0 then
            local key = (q ~= "normal") and (n .. "@" .. q) or n
            l_rates[key] = MCP.round(v, 2)
          end
        end
      end
      if next(k_rates) ~= nil then r.kills_per_min = k_rates end
      if next(l_rates) ~= nil then r.losses_per_min = l_rates end
    end
  end)
end
if args.include_builds then
  pcall(function()
    local b = force.get_entity_build_count_statistics(surface)
    if b then
      r.entities_built = top_map(b.input_quality_counts, args.limit or 50)
      r.entities_mined_or_lost = top_map(b.output_quality_counts, args.limit or 50)
      local b_rates = {}
      for q, tbl in pairs(b.input_quality_counts or {}) do
        for n, _ in pairs(tbl) do
          local v = b.get_flow_count({ name = { name = n, quality = q }, category = "input", precision_index = precision, count = false }) or 0
          if v > 0 then
            local key = (q ~= "normal") and (n .. "@" .. q) or n
            b_rates[key] = MCP.round(v, 2)
          end
        end
      end
      if next(b_rates) ~= nil then r.entities_built_per_min = b_rates end
    end
  end)
end
if args.include_pollution then
  pcall(function()
    local ps = game.get_pollution_statistics(surface)
    r.pollution_produced_by = ps.input_counts
    r.pollution_absorbed_by = ps.output_counts
    local em_m, ab_m = 0, 0
    for n, _ in pairs(ps.input_counts or {}) do
      em_m = em_m + (ps.get_flow_count({ name = n, category = "input", precision_index = precision, count = false }) or 0)
    end
    for n, _ in pairs(ps.output_counts or {}) do
      ab_m = ab_m + (ps.get_flow_count({ name = n, category = "output", precision_index = precision, count = false }) or 0)
    end
    r.pollution_emission_per_min = MCP.round(em_m, 2)
    r.pollution_absorption_per_min = MCP.round(ab_m, 2)
    r.pollution_net_per_min = MCP.round(em_m - ab_m, 2)
  end)
end
return r
