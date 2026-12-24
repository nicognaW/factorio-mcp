-- diagnose_stalled: 1-call read-only summary of ALL stalled/starved producers (mall & intermediate health check).
-- Pinpoints exact per-ingredient `feed_status` (`no_feed_connected`, `inserter_misoriented_or_unpowered`,
-- `same_lane_contamination`, `empty_supply_lane`, `no_power`, `no_fuel`, `no_recipe`) + nearest supply hint
-- so agents immediately spot dead links instead of polling empty output chests!
local surface = MCP.surface(args)
local force = MCP.force(args)
local fair = args._fair_play == true

local area = MCP.area(args)
local include_full_output = args.include_full_output == true
local include_nearest = (args.include_nearest_source ~= false)
local nearest_r = math.max(5, math.min(48, math.floor(tonumber(args.nearest_source_radius) or 30)))
local limit = math.max(1, math.min(100, math.floor(tonumber(args.limit) or 40)))

local req_types = args.types
if type(req_types) ~= "table" or #req_types == 0 then
  req_types = { "assembling-machine", "furnace", "rocket-silo", "lab" }
end

local flt = { force = force, type = req_types }
if area then flt.area = area end
local ents = surface.find_entities_filtered(flt)

local istats = force.get_item_production_statistics(surface)
local fstats = force.get_fluid_production_statistics(surface)
local p1m = defines.flow_precision_index.one_minute
local rate_cache = {}
local function prod_rate_1m(name)
  if not name then return nil end
  if rate_cache[name] ~= nil then return rate_cache[name] end
  local v = 0
  if prototypes.item[name] and istats then
    pcall(function()
      v = istats.get_flow_count({ name = { name = name, quality = "normal" }, category = "input", precision_index = p1m, count = false }) or 0
    end)
  elseif prototypes.fluid[name] and fstats then
    pcall(function()
      v = fstats.get_flow_count({ name = name, category = "input", precision_index = p1m, count = false }) or 0
    end)
  end
  v = MCP.round(v, 2)
  rate_cache[name] = v
  return v
end

local working_count = 0
local full_output_count = 0
local stalled_count = 0
local by_feed_status = {}
local rows = {}

local severity_rank = {
  same_lane_contamination = 1,
  inserter_misoriented_or_unpowered = 2,
  no_feed_connected = 3,
  no_power = 4,
  no_fuel = 5,
  no_recipe = 6,
  empty_supply_lane = 7,
  full_output = 8,
  other = 9,
}

-- Cap expensive nearest_source searches per call to stay strictly UPS-safe on large factories
local nearest_budget = 16
local trace_budget = 24

local function get_recipe_name_and_product(e)
  local rname, first_prod = nil, nil
  if e.type == "lab" then
    local cr = force.current_research
    return cr and cr.name or nil, nil
  elseif e.type == "mining-drill" then
    pcall(function()
      local mt = e.mining_target
      if mt and mt.valid then rname = mt.name; first_prod = mt.name end
    end)
    return rname, first_prod
  end
  pcall(function()
    local rec = e.get_recipe()
    if not rec and e.type == "furnace" then
      local pr = e.previous_recipe
      if pr then
        if type(pr) == "table" and pr.name then
          rec = (type(pr.name) == "table") and pr.name or prototypes.recipe[pr.name]
        else
          rec = pr
        end
      end
    end
    if rec then
      rname = rec.name
      if rec.products and rec.products[1] and rec.products[1].name then
        first_prod = rec.products[1].name
      end
    end
  end)
  return rname, first_prod
end

for i = 1, #ents do
  local e = ents[i]
  if e.valid and (not fair or MCP.can_see(surface, force, e)) then
    local st = e.status
    if st == defines.entity_status.working or st == defines.entity_status.normal then
      working_count = working_count + 1
    elseif st == defines.entity_status.full_output
      or st == defines.entity_status.not_enough_space_in_output
      or st == defines.entity_status.waiting_for_space_in_destination
    then
      full_output_count = full_output_count + 1
      if include_full_output then
        local rname, first_prod = get_recipe_name_and_product(e)
        by_feed_status.full_output = (by_feed_status.full_output or 0) + 1
        rows[#rows + 1] = {
          _rank = severity_rank.full_output,
          unit_number = e.unit_number,
          machine = e.name,
          type = e.type,
          recipe = rname,
          position = MCP.P(e.position),
          status = MCP.status_name(e) or tostring(st),
          produced_per_min = first_prod and prod_rate_1m(first_prod) or nil,
          feed_status = "full_output",
          upstream_cause = "output backed up (full_output / waiting_for_space)",
        }
      end
    else
      stalled_count = stalled_count + 1
      local sname = MCP.status_name(e) or tostring(st)
      local rname, first_prod = get_recipe_name_and_product(e)
      local fstatus = "other"
      local missing = nil
      local feeds = nil
      local cause = sname

      if sname == "no_power" or sname == "low_power" then
        fstatus = "no_power"
        cause = sname .. " — connect electric pole to main grid"
      elseif sname == "no_fuel" then
        fstatus = "no_fuel"
        cause = "out of fuel — restore coal/fuel belt or refuel"
      elseif sname == "no_recipe" then
        fstatus = "no_recipe"
        cause = "no recipe configured"
      elseif sname == "no_minable_resources" then
        fstatus = "other"
        cause = "ore patch depleted under mining drill"
      elseif sname == "item_ingredient_shortage"
        or sname == "no_ingredients"
        or sname == "missing_science_packs"
        or sname == "no_input_fluid"
        or sname == "fluid_ingredient_shortage"
      then
        local allow_trace = (trace_budget > 0)
        if allow_trace then trace_budget = trace_budget - 1 end
        local allow_near = include_nearest and (nearest_budget > 0)
        local diag = MCP.diagnose_machine_feeds(surface, force, e, {
          trace_upstream = allow_trace,
          include_nearest_source = allow_near,
          nearest_source_radius = nearest_r,
          fair = fair,
        })
        if diag then
          rname = diag.recipe or rname
          missing = diag.missing_ingredients
          feeds = diag.ingredient_feeds
          fstatus = diag.primary_feed_status or "empty_supply_lane"
          if type(feeds) == "table" then
            -- Decrement nearest budget only when an actual nearest lookup was needed
            local primary_inf = feeds[1]
            for _, inf in ipairs(feeds) do
              if inf.feed_status == "no_feed_connected" and allow_near then
                nearest_budget = math.max(0, nearest_budget - 1)
              end
              if inf.feed_status == fstatus then
                primary_inf = inf
                break
              end
            end
            if primary_inf then
              if fstatus == "no_feed_connected" then
                if primary_inf.type == "fluid" then
                  cause = string.format("no_feed_connected: fluid '%s' (%s)", primary_inf.item, primary_inf.fluid_cause or "disconnected_no_pipe_attached")
                elseif primary_inf.nearest_source then
                  local ns = primary_inf.nearest_source
                  cause = string.format(
                    "no_feed_connected: '%s' has no input inserter/belt (nearest %s '%s' at (%.1f, %.1f), %.1f tiles away)",
                    primary_inf.item, ns.kind, ns.name, ns.position.x, ns.position.y, ns.distance
                  )
                else
                  cause = string.format("no_feed_connected: '%s' has no input inserter/belt (no supply within %d tiles)", primary_inf.item, nearest_r)
                end
              elseif fstatus == "inserter_misoriented_or_unpowered" then
                local ii = primary_inf.inserter_issue or {}
                cause = string.format(
                  "inserter_misoriented_or_unpowered: '%s' blocked by inserter at (%.1f, %.1f) (%s)",
                  primary_inf.item, ii.position and ii.position.x or 0, ii.position and ii.position.y or 0, ii.reason or "misoriented"
                )
              elseif fstatus == "same_lane_contamination" then
                local cm = primary_inf.contamination or {}
                local bp = cm.belt_position
                cause = string.format(
                  "same_lane_contamination: '%s' blocked by foreign items on belt at (%.1f, %.1f)",
                  primary_inf.item, bp and bp.x or 0, bp and bp.y or 0
                )
              else
                local up_rate = prod_rate_1m(primary_inf.item)
                cause = string.format("empty_supply_lane: '%s' supply lane starved (global prod %.1f/m)", primary_inf.item, up_rate or 0)
              end
            end
          end
        end
      end

      by_feed_status[fstatus] = (by_feed_status[fstatus] or 0) + 1
      local p_rate = first_prod and prod_rate_1m(first_prod) or nil
      rows[#rows + 1] = {
        _rank = severity_rank[fstatus] or 9,
        _zero_prod = (p_rate == 0) and 0 or 1,
        unit_number = e.unit_number,
        machine = e.name,
        type = e.type,
        recipe = rname,
        position = MCP.P(e.position),
        status = sname,
        produced_per_min = p_rate,
        missing_ingredients = missing,
        feed_status = fstatus,
        ingredient_feeds = feeds,
        upstream_cause = cause,
      }
    end
  end
end

table.sort(rows, function(a, b)
  if a._rank ~= b._rank then return a._rank < b._rank end
  if (a._zero_prod or 1) ~= (b._zero_prod or 1) then return (a._zero_prod or 1) < (b._zero_prod or 1) end
  return (a.unit_number or 0) < (b.unit_number or 0)
end)

local out_rows = {}
for i = 1, math.min(#rows, limit) do
  local r = rows[i]
  r._rank = nil
  r._zero_prod = nil
  out_rows[#out_rows + 1] = r
end

local hints = {}
if (by_feed_status.no_feed_connected or 0) > 0 then
  hints[#hints + 1] = string.format("%d stalled machine(s) have NO feed connected for a missing ingredient — check `ingredient_feeds[].nearest_source` to route supply!", by_feed_status.no_feed_connected)
end
if (by_feed_status.inserter_misoriented_or_unpowered or 0) > 0 then
  hints[#hints + 1] = string.format("%d stalled machine(s) have an unpowered, misoriented, or wrong-filter inserter — fix power/direction/filter!", by_feed_status.inserter_misoriented_or_unpowered)
end
if (by_feed_status.same_lane_contamination or 0) > 0 then
  hints[#hints + 1] = string.format("%d stalled machine(s) have same-lane belt contamination — flush with ai_flush_belt and remove upstream leak!", by_feed_status.same_lane_contamination)
end

return {
  ok = true,
  surface = surface.name,
  summary = {
    machines_scanned = working_count + full_output_count + stalled_count,
    working = working_count,
    full_output = full_output_count,
    stalled = stalled_count,
    returned = #out_rows,
    truncated = (#rows > limit) or nil,
    by_feed_status = by_feed_status,
  },
  stalled_machines = MCP.arr(out_rows),
  hints = (#hints > 0) and MCP.arr(hints) or nil,
}
