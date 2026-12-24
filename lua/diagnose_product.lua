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
  local ing_feed_agg = {}
  local contam_samples = {}
  local no_feed_samples = {}
  local bad_ins_samples = {}
  local fluid_samples = {}
  local power_samples = {}
  local fuel_samples = {}
  local overlapping_samples = {}
  local feed_rank = {
    same_lane_contamination = 1,
    inserter_misoriented_or_unpowered = 2,
    no_feed_connected = 3,
    empty_supply_lane = 4,
  }
  local feed_diag_budget = 6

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
              local ag = ing_feed_agg[mf]
              if not ag then ag = { counts = {}, best_rank = 99 }; ing_feed_agg[mf] = ag end
              local fstat = (fd.likely_cause == "disconnected_no_pipe_attached") and "no_feed_connected" or "empty_supply_lane"
              ag.counts[fstat] = (ag.counts[fstat] or 0) + 1
              if (feed_rank[fstat] or 99) < ag.best_rank then
                ag.best_rank = feed_rank[fstat] or 99
                ag.feed_status = fstat
                ag.sample_machine = { unit_number = e.unit_number, name = e.name, position = MCP.P(e.position) }
              end
            end
          end
        end
      elseif sname == "item_ingredient_shortage" or sname == "no_ingredients" then
        local do_deep = (feed_diag_budget > 0)
        if do_deep then feed_diag_budget = feed_diag_budget - 1 end
        local sd = MCP.diagnose_machine_feeds(surface, force, e, {
          trace_upstream = do_deep and (#contam_samples < 3),
          include_nearest_source = do_deep and (#no_feed_samples < 3),
          nearest_source_radius = 30,
          fair = fair,
        })
        if sd then
          if type(sd.missing_ingredients) == "table" then
            for _, mi in ipairs(sd.missing_ingredients) do
              missing_ing_counts[mi] = (missing_ing_counts[mi] or 0) + 1
            end
          end
          if type(sd.ingredient_feeds) == "table" then
            for _, inf in ipairs(sd.ingredient_feeds) do
              local iname = inf.item
              local fstat = inf.feed_status or "empty_supply_lane"
              local ag = ing_feed_agg[iname]
              if not ag then ag = { counts = {}, best_rank = 99 }; ing_feed_agg[iname] = ag end
              ag.counts[fstat] = (ag.counts[fstat] or 0) + 1
              local rk = feed_rank[fstat] or 50
              if rk < ag.best_rank or (rk == ag.best_rank and not ag.nearest_source and inf.nearest_source) then
                ag.best_rank = rk
                ag.feed_status = fstat
                ag.sample_machine = { unit_number = e.unit_number, name = e.name, position = MCP.P(e.position) }
                if inf.nearest_source then ag.nearest_source = inf.nearest_source end
                if inf.inserter_issue then ag.inserter_issue = inf.inserter_issue end
                if inf.contamination then ag.contamination = inf.contamination end
              end
              if fstat == "no_feed_connected" and #no_feed_samples < 3 then
                no_feed_samples[#no_feed_samples + 1] = {
                  missing_ingredient = iname,
                  machine = { unit_number = e.unit_number, name = e.name, position = MCP.P(e.position) },
                  nearest_source = inf.nearest_source,
                }
              elseif fstat == "inserter_misoriented_or_unpowered" and #bad_ins_samples < 3 then
                bad_ins_samples[#bad_ins_samples + 1] = {
                  missing_ingredient = iname,
                  machine = { unit_number = e.unit_number, name = e.name, position = MCP.P(e.position) },
                  inserter_issue = inf.inserter_issue,
                }
              end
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
    local ag = ing_feed_agg[iname]
    local row = {
      item = iname,
      starved_machines = cnt,
      feed_status = ag and ag.feed_status or nil,
      feed_status_counts = (ag and next(ag.counts)) and ag.counts or nil,
      sample_machine = ag and ag.sample_machine or nil,
      nearest_source = ag and ag.nearest_source or nil,
      inserter_issue = ag and ag.inserter_issue or nil,
      contamination = ag and ag.contamination or nil,
    }
    sorted_missing[#sorted_missing + 1] = row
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

  -- Dynamic belt-throughput & machine-ratio budget (depth == 1) so smelting/assembler rows never overshoot belt capacity!
  local throughput_budget = nil
  if depth == 1 and #list > 0 then
    pcall(function()
      local total_in = {}
      local total_out = 0
      local by_machine = {}
      local sample_ing_per_m = {}
      for _, e in ipairs(list) do
        if e.valid and e.type ~= "mining-drill" and e.type ~= "offshore-pump" then
          local rec = e.get_recipe() or (e.type == "furnace" and e.previous_recipe or nil)
          local spd = e.crafting_speed or 0
          if rec and rec.energy and rec.energy > 0 and spd > 0 then
            local cpm = (spd / rec.energy) * 60.0
            by_machine[e.name] = (by_machine[e.name] or 0) + 1
            for _, ing in ipairs(rec.ingredients or {}) do
              if ing and ing.name and ing.type ~= "fluid" then
                local r = (tonumber(ing.amount) or 0) * cpm
                total_in[ing.name] = (total_in[ing.name] or 0) + r
                if not sample_ing_per_m[ing.name] then sample_ing_per_m[ing.name] = r end
              end
            end
            for _, pr in ipairs(rec.products or {}) do
              if pr and pr.name == item_name then
                local amt = tonumber(pr.amount) or ((pr.amount_min and pr.amount_max) and (pr.amount_min + pr.amount_max) * 0.5 or 0)
                total_out = total_out + amt * cpm
              end
            end
          end
        end
      end
      if total_out > 0 or next(total_in) then
        local yb = (prototypes.entity["transport-belt"] and prototypes.entity["transport-belt"].belt_speed or 0.03125) * 480.0 * 60.0
        local rb = (prototypes.entity["fast-transport-belt"] and prototypes.entity["fast-transport-belt"].belt_speed or 0.0625) * 480.0 * 60.0
        local drill_rate = 30.0 * (1.0 + (force.mining_drill_productivity_bonus or 0))
        local ing_budgets = {}
        local belt_warn = nil
        for iname, dem in pairs(total_in) do
          local full_yb = MCP.round(dem / yb, 2)
          local half_yb = MCP.round(dem / (yb * 0.5), 2)
          local full_rb = MCP.round(dem / rb, 2)
          local per_m = sample_ing_per_m[iname] or 0
          local max_m_yb = (per_m > 0) and MCP.round(yb / per_m, 1) or nil
          local max_m_yb_half = (per_m > 0) and MCP.round((yb * 0.5) / per_m, 1) or nil
          local row = {
            item = iname,
            demand_per_min = MCP.round(dem, 1),
            yellow_belts_needed = full_yb,
            yellow_half_lanes_needed = half_yb,
            red_belts_needed = full_rb,
            max_machines_per_yellow_belt = max_m_yb,
            max_machines_per_yellow_half_lane = max_m_yb_half,
          }
          if iname:find("-ore", 1, true) or iname == "coal" or iname == "stone" then
            row.electric_drills_needed = math.ceil(dem / math.max(1, drill_rate))
          end
          if stalled > 0 and half_yb > 1.05 and not belt_warn then
            belt_warn = string.format(
              "BELT CAPACITY CHECK: %d machine(s) demand %.0f/m '%s' (needs %.2f full yellow belts / %.2f half-lanes; max ~%s machines per full yellow belt or %s per half-lane) — run scan_belt_lines(anomalies_only=true) to check for overloaded_belt_line!",
              #list, dem, iname, full_yb, half_yb, tostring(max_m_yb or "?"), tostring(max_m_yb_half or "?")
            )
          end
          ing_budgets[#ing_budgets + 1] = row
        end
        table.sort(ing_budgets, function(a, b) return a.demand_per_min > b.demand_per_min end)
        throughput_budget = {
          machines_by_type = by_machine,
          max_output_per_min = MCP.round(total_out, 1),
          actual_output_per_min = prod,
          efficiency_pct = (total_out > 0) and MCP.round((prod / total_out) * 100.0, 1) or nil,
          yellow_belt_capacity_per_min = MCP.round(yb, 1),
          red_belt_capacity_per_min = MCP.round(rb, 1),
          input_demand = MCP.arr(ing_budgets),
          belt_capacity_warning = belt_warn,
        }
      end
    end)
  end

  -- Spatial producer bank breakdown (depth == 1) so starved furnace/assembler rows at specific
  -- coordinates (e.g. a half-belt-overloaded smelting bank) are immediately pinpointed with bounds.
  local producer_clusters = nil
  if depth == 1 and #list > 0 then
    pcall(function()
      local clusters = {}
      local max_dist2 = 16 * 16
      for _, e in ipairs(list) do
        if e.valid then
          local ex, ey = e.position.x, e.position.y
          local st = e.status
          local is_work = (st == defines.entity_status.working or st == defines.entity_status.normal)
          local is_starved = (st == defines.entity_status.no_ingredients or st == defines.entity_status.item_ingredient_shortage)
          local best_cl = nil
          for _, cl in ipairs(clusters) do
            if ex >= cl.min_x - 16 and ex <= cl.max_x + 16 and ey >= cl.min_y - 16 and ey <= cl.max_y + 16 then
              local dx = ex - (cl.sum_x / cl.total)
              local dy = ey - (cl.sum_y / cl.total)
              if (dx * dx + dy * dy) <= max_dist2 or (ex >= cl.min_x - 8 and ex <= cl.max_x + 8 and ey >= cl.min_y - 8 and ey <= cl.max_y + 8) then
                best_cl = cl
                break
              end
            end
          end
          if not best_cl then
            best_cl = {
              min_x = ex, max_x = ex, min_y = ey, max_y = ey,
              sum_x = 0, sum_y = 0, total = 0, working = 0, starved = 0,
              by_type = {},
            }
            clusters[#clusters + 1] = best_cl
          end
          if ex < best_cl.min_x then best_cl.min_x = ex end
          if ex > best_cl.max_x then best_cl.max_x = ex end
          if ey < best_cl.min_y then best_cl.min_y = ey end
          if ey > best_cl.max_y then best_cl.max_y = ey end
          best_cl.sum_x = best_cl.sum_x + ex
          best_cl.sum_y = best_cl.sum_y + ey
          best_cl.total = best_cl.total + 1
          if is_work then best_cl.working = best_cl.working + 1 end
          if is_starved then best_cl.starved = best_cl.starved + 1 end
          best_cl.by_type[e.name] = (best_cl.by_type[e.name] or 0) + 1
        end
      end
      table.sort(clusters, function(a, b)
        if a.starved ~= b.starved then return a.starved > b.starved end
        return a.total > b.total
      end)
      local out_cl = {}
      for i = 1, math.min(#clusters, 8) do
        local cl = clusters[i]
        out_cl[#out_cl + 1] = {
          center = { x = MCP.round(cl.sum_x / cl.total, 1), y = MCP.round(cl.sum_y / cl.total, 1) },
          bounds = {
            left_top = { x = math.floor(cl.min_x) - 2, y = math.floor(cl.min_y) - 2 },
            right_bottom = { x = math.ceil(cl.max_x) + 2, y = math.ceil(cl.max_y) + 2 },
          },
          machines_total = cl.total,
          machines_working = cl.working,
          machines_starved = cl.starved,
          working_pct = MCP.round((cl.working / math.max(1, cl.total)) * 100.0, 1),
          machines_by_type = cl.by_type,
        }
      end
      if #out_cl > 0 then producer_clusters = MCP.arr(out_cl) end
    end)
  end

  -- Universal downstream demand & consumer starvation check (depth == 1, zero-cheat own-force scan).
  -- Catches rate-limited lines (e.g. 1 military-science-pack assembler running at 100% while 10/12 labs
  -- sit dark waiting for packs) where actual consumption cannot exceed production so `cons > prod` is false!
  local downstream_demand = nil
  if depth == 1 then
    pcall(function()
      local ip = prototypes.item[item_name]
      local is_science_tool = (ip ~= nil and ip.type == "tool")
      local is_fluid = (prototypes.fluid[item_name] ~= nil)
      local consumers_total = 0
      local consumers_starved = 0
      local est_demand = 0
      local sample_starved = {}
      local consumer_kind = "machines"

      if is_science_tool then
        local cur = force.current_research
        local req_amt = nil
        if cur and cur.valid then
          for _, ing in ipairs(cur.research_unit_ingredients or {}) do
            if ing and ing.name == item_name then
              req_amt = tonumber(ing.amount) or 1
              break
            end
          end
        end
        if req_amt and req_amt > 0 then
          consumer_kind = "labs"
          local unit_secs = math.max(1.0, (tonumber(cur.research_unit_energy) or 1800) / 60.0)
          local speed_mod = tonumber(force.laboratory_speed_modifier) or 0
          local labs = surface.find_entities_filtered({ force = force, type = "lab" })
          for _, lb in ipairs(labs) do
            if lb.valid and (not fair or MCP.can_see(surface, force, lb)) then
              consumers_total = consumers_total + 1
              local lspd = 1.0
              pcall(function()
                local pr = lb.prototype
                if pr.get_researching_speed then
                  lspd = tonumber(pr.get_researching_speed(lb.quality)) or 1.0
                elseif pr.researching_speed then
                  lspd = tonumber(pr.researching_speed) or 1.0
                end
              end)
              est_demand = est_demand + ((lspd * (1.0 + speed_mod)) / unit_secs) * 60.0 * req_amt
              local st = lb.status
              if st == defines.entity_status.missing_science_packs then
                local has_cnt = 0
                pcall(function()
                  local inv = lb.get_inventory(defines.inventory.lab_input)
                  if inv and inv.valid then
                    has_cnt = inv.get_item_count(item_name) or 0
                  end
                end)
                if has_cnt < req_amt then
                  consumers_starved = consumers_starved + 1
                  if #sample_starved < 4 then
                    sample_starved[#sample_starved + 1] = {
                      name = lb.name,
                      unit_number = lb.unit_number,
                      position = MCP.P(lb.position),
                      status = "missing_science_packs",
                    }
                  end
                end
              end
            end
          end
        end
      end

      -- Reuse the already-scanned `all_machines` list for downstream recipe consumers (zero extra surface scan)
      if consumers_total == 0 then
        for _, m in ipairs(all_machines) do
          if m.valid and (not fair or MCP.can_see(surface, force, m)) and m.type ~= "mining-drill" and m.type ~= "offshore-pump" then
            local rec = nil
            pcall(function()
              rec = m.get_recipe()
              if not rec and m.type == "furnace" then rec = m.previous_recipe end
            end)
            if rec and rec.ingredients then
              local req_amt = nil
              for _, ing in ipairs(rec.ingredients) do
                if ing and ing.name == item_name then
                  req_amt = tonumber(ing.amount) or 1
                  break
                end
              end
              if req_amt and req_amt > 0 then
                consumers_total = consumers_total + 1
                local spd = tonumber(m.crafting_speed) or 0
                local ene = tonumber(rec.energy) or 0
                if spd > 0 and ene > 0 then
                  est_demand = est_demand + (spd / ene) * 60.0 * req_amt
                end
                local st = m.status
                local maybe_starved = (
                  st == defines.entity_status.no_ingredients
                  or st == defines.entity_status.item_ingredient_shortage
                  or (is_fluid and (st == defines.entity_status.no_input_fluid or st == defines.entity_status.fluid_ingredient_shortage))
                )
                if maybe_starved then
                  local lacking = false
                  if is_fluid then
                    local fcnt = 0
                    pcall(function() fcnt = m.get_fluid_count(item_name) or 0 end)
                    lacking = (fcnt < req_amt)
                  else
                    local icnt = 0
                    pcall(function()
                      local inv = nil
                      if m.type == "furnace" and defines.inventory.furnace_source then
                        inv = m.get_inventory(defines.inventory.furnace_source)
                      elseif defines.inventory.crafter_input then
                        inv = m.get_inventory(defines.inventory.crafter_input)
                      elseif defines.inventory.assembling_machine_input then
                        inv = m.get_inventory(defines.inventory.assembling_machine_input)
                      end
                      if inv and inv.valid then
                        icnt = inv.get_item_count(item_name) or 0
                      end
                    end)
                    lacking = (icnt < req_amt)
                  end
                  if lacking then
                    consumers_starved = consumers_starved + 1
                    if #sample_starved < 4 then
                      sample_starved[#sample_starved + 1] = {
                        name = m.name,
                        unit_number = m.unit_number,
                        position = MCP.P(m.position),
                        status = MCP.status_name(m) or tostring(st),
                      }
                    end
                  end
                end
              end
            end
          end
        end
      end

      if consumers_total > 0 then
        local max_out = throughput_budget and throughput_budget.max_output_per_min or nil
        local effective_out = math.max(prod, 0)
        if effective_out == 0 and max_out and working > 0 then
          effective_out = max_out * (working / math.max(1, #list))
        end
        local add_needed = nil
        if est_demand > 0 and max_out and max_out > 0 and #list > 0 then
          local per_machine = max_out / #list
          if per_machine > 0 and est_demand > max_out then
            add_needed = math.ceil((est_demand - max_out) / per_machine)
          end
        end
        downstream_demand = {
          consumer_kind = consumer_kind,
          consumers_total = consumers_total,
          consumers_starved = consumers_starved,
          estimated_demand_per_min = MCP.round(est_demand, 1),
          actual_prod_per_min = prod,
          max_producer_output_per_min = max_out,
          coverage_pct = (est_demand > 0) and MCP.round((effective_out / est_demand) * 100.0, 1) or nil,
          additional_machines_needed = add_needed,
          sample_starved = (#sample_starved > 0) and MCP.arr(sample_starved) or nil,
        }
      end
    end)
  end

  local node = {
    depth = depth,
    item = item_name,
    produced_per_min = prod,
    consumed_per_min = cons,
    machines_total = #list,
    machines_working = working,
    machines_stalled = stalled,
    throughput_budget = throughput_budget,
    downstream_demand = downstream_demand,
    producer_clusters = producer_clusters,
    stalled_by_status = next(by_status) and by_status or nil,
    missing_ingredients = (#sorted_missing > 0) and MCP.arr(sorted_missing) or nil,
    contaminated_belts = (#contam_samples > 0) and MCP.arr(contam_samples) or nil,
    no_feed_issues = (#no_feed_samples > 0) and MCP.arr(no_feed_samples) or nil,
    inserter_issues = (#bad_ins_samples > 0) and MCP.arr(bad_ins_samples) or nil,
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
      feed_status = "same_lane_contamination",
      item = item_name,
      sample = contam_samples[1],
      summary = string.format("Input belt feeding '%s' is contaminated (see contaminated_belts & upstream_sources) — remove source and flush belt with ai_flush_belt.", item_name),
    }
    return
  end
  if #bad_ins_samples > 0 and not root_cause then
    local bi = bad_ins_samples[1]
    local ii = bi.inserter_issue or {}
    root_cause = {
      kind = "inserter_misoriented_or_unpowered",
      feed_status = "inserter_misoriented_or_unpowered",
      item = item_name,
      missing_ingredient = bi.missing_ingredient,
      machine = bi.machine,
      inserter_issue = ii,
      summary = string.format(
        "'%s' producer at (%.1f, %.1f) is starved for '%s' because inserter at (%.1f, %.1f) is %s — fix power, filter, or direction.",
        item_name,
        bi.machine.position.x, bi.machine.position.y,
        bi.missing_ingredient,
        ii.position and ii.position.x or 0, ii.position and ii.position.y or 0,
        ii.reason or "misoriented"
      ),
    }
    return
  end
  if #no_feed_samples > 0 and not root_cause then
    local nf = no_feed_samples[1]
    local ns = nf.nearest_source
    local ns_txt = ns
      and string.format(" (nearest supply: %s '%s' at (%.1f, %.1f), %.1f tiles away)", ns.kind, ns.name, ns.position.x, ns.position.y, ns.distance)
      or " (no charted supply found within 30 tiles)"
    root_cause = {
      kind = "no_feed_connected",
      feed_status = "no_feed_connected",
      item = item_name,
      missing_ingredient = nf.missing_ingredient,
      machine = nf.machine,
      nearest_source = ns,
      summary = string.format(
        "'%s' producer %s at (%.1f, %.1f) has NO input feed connected for '%s'%s — route a belt or add an inserter.",
        item_name, nf.machine.name, nf.machine.position.x, nf.machine.position.y, nf.missing_ingredient, ns_txt
      ),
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
      feed_status = "no_feed_connected",
      item = item_name,
      sample = fluid_samples[1],
      summary = string.format("'%s' producer at (%.1f, %.1f) has disconnected fluid pipe — connect via plan_pipe_route.", item_name, fluid_samples[1].position.x, fluid_samples[1].position.y),
    }
    return
  end

  -- Otherwise recurse into top 2 missing upstream ingredients (which are starved empty_supply_lane/pipe)!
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
      downstream_demand = downstream_demand,
      summary = string.format("'%s' producers are working (%d/%d) but under-sized (prod %.1f/m < cons %.1f/m) — add more machines or upgrade to faster tier via ai_order_upgrade / ai_place(replace_existing=true).", item_name, working, #list, prod, cons),
    }
  elseif depth == 1 and not root_cause and downstream_demand and downstream_demand.consumers_starved > 0 then
    local dd = downstream_demand
    local starved_ratio = dd.consumers_starved / math.max(1, dd.consumers_total)
    local significant = (dd.consumer_kind == "labs" and (dd.consumers_starved >= 2 or starved_ratio >= 0.25))
      or (dd.consumers_starved >= 2)
      or (dd.consumers_total == 1 and dd.consumers_starved == 1 and (dd.coverage_pct or 100) < 70)
    if significant then
      if backed_sample then
        local blk = node_output_blockage or MCP.inspect_output_blockage(surface, force, backed_sample, item_name, 96)
        root_cause = {
          kind = "delivery_deadlock",
          item = item_name,
          downstream_demand = dd,
          output_blockage = blk,
          summary = string.format(
            "Delivery bottleneck: %d/%d downstream %s are starved for '%s' while producer(s) are output-backed-up (prod %.1f/m vs demand %.1f/m) — run trace_item_flow(item='%s') and clear downstream belt jam / missing inserter!",
            dd.consumers_starved, dd.consumers_total, dd.consumer_kind, item_name, prod, dd.estimated_demand_per_min or 0, item_name
          ),
        }
      else
        local scale_hint = dd.additional_machines_needed
          and string.format(" (add ~%d more producer machine(s) or upgrade tier to match %.1f/m demand)", dd.additional_machines_needed, dd.estimated_demand_per_min or 0)
          or " (add more producer machines or check delivery belt throughput via trace_item_flow)"
        root_cause = {
          kind = "insufficient_capacity",
          item = item_name,
          downstream_demand = dd,
          summary = string.format(
            "INSUFFICIENT THROUGHPUT: '%s' producers (%d/%d working, prod %.1f/m, max %.1f/m) cannot keep up with %d/%d starved downstream %s (estimated demand %.1f/m)%s — DO NOT treat this line as healthy!",
            item_name, working, #list, prod, dd.max_producer_output_per_min or prod,
            dd.consumers_starved, dd.consumers_total, dd.consumer_kind, dd.estimated_demand_per_min or 0, scale_hint
          ),
        }
      end
    end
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
