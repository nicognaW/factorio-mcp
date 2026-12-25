-- scan_belt_lines: Whole-line connected belt graph scanner (read-only, strictly fair-play).
-- Traces every connected transport-belt + underground-belt + splitter component end-to-end
-- and classifies upstream_producers, downstream_consumers, observed_items (per lane), plus
-- 3 high-signal topological anomaly flags:
--   1) stray_or_orphan_item: item sitting on a belt line with 0 active upstream producers
--   2) miswired_consumer: downstream machine expects item(s) X while line producers only output Y
--   3) dead_feeder_line: line has 0 active upstream producers OR 0 downstream consumers (returns bbox/tiles for cleanup)
local surface = MCP.surface(args)
local force = MCP.force(args)
local fair = args._fair_play == true

local max_lines = math.max(1, math.min(100, math.floor(tonumber(args.max_lines) or 25)))
local sample_limit = math.max(1, math.min(32, math.floor(tonumber(args.sample_limit) or 8)))
local anomalies_only = (args.anomalies_only == true)
local include_tiles = (args.include_tiles == true)

local seed_pos = nil
if type(args.position) == "table" then
  local sx = tonumber(args.position.x or args.position[1])
  local sy = tonumber(args.position.y or args.position[2])
  if sx and sy then seed_pos = { x = sx, y = sy } end
elseif args.x ~= nil and args.y ~= nil then
  local sx, sy = tonumber(args.x), tonumber(args.y)
  if sx and sy then seed_pos = { x = sx, y = sy } end
end
local seed_radius = seed_pos and math.max(0.5, math.min(64, tonumber(args.radius) or 1.5)) or nil
local area = (not seed_pos) and MCP.area(args) or nil

local flt = { force = force, type = { "transport-belt", "underground-belt", "splitter" } }
if area then flt.area = area end

local raw = surface.find_entities_filtered(flt)
local belts = {}
local by_tile = {}
local belt_idx_by_un = {}
local function tkey(tx, ty) return tx * 100000 + ty end

local MAX_SCAN = 6000
for i = 1, #raw do
  if #belts >= MAX_SCAN then break end
  local e = raw[i]
  if e.valid and (not fair or MCP.can_see(surface, force, e)) then
    local idx = #belts + 1
    belts[idx] = e
    if e.unit_number then belt_idx_by_un[e.unit_number] = idx end
    local bb = e.bounding_box
    local x0, y0 = math.floor(bb.left_top.x + 0.05), math.floor(bb.left_top.y + 0.05)
    local x1, y1 = math.ceil(bb.right_bottom.x - 0.05) - 1, math.ceil(bb.right_bottom.y - 0.05) - 1
    if x1 < x0 then x1 = x0 end
    if y1 < y0 then y1 = y0 end
    for ty = y0, y1 do
      for tx = x0, x1 do
        by_tile[tkey(tx, ty)] = idx
      end
    end
  end
end

local function dir_delta(d)
  if d == defines.direction.north then return 0, -1
  elseif d == defines.direction.east then return 1, 0
  elseif d == defines.direction.south then return 0, 1
  elseif d == defines.direction.west then return -1, 0 end
  return 0, 0
end

local function opp_dir(d) return (d + 8) % 16 end

local function belt_tiles(e)
  local bb = e.bounding_box
  local x0, y0 = math.floor(bb.left_top.x + 0.05), math.floor(bb.left_top.y + 0.05)
  local x1, y1 = math.ceil(bb.right_bottom.x - 0.05) - 1, math.ceil(bb.right_bottom.y - 0.05) - 1
  if x1 < x0 then x1 = x0 end
  if y1 < y0 then y1 = y0 end
  return x0, y0, x1, y1
end

-- Union-Find for O(N) connected belt components across belts, underground pairs, and splitters.
local parent = {}
for i = 1, #belts do parent[i] = i end
local function uf_find(i)
  local r = i
  while parent[r] ~= r do r = parent[r] end
  while parent[i] ~= r do
    local nxt = parent[i]
    parent[i] = r
    i = nxt
  end
  return r
end
local function uf_union(a, b)
  if not a or not b then return end
  local ra, rb = uf_find(a), uf_find(b)
  if ra ~= rb then parent[rb] = ra end
end

for i = 1, #belts do
  local e = belts[i]
  local dx, dy = dir_delta(e.direction)
  local opp = opp_dir(e.direction)
  if e.type == "underground-belt" then
    local btg, nb = nil, nil
    pcall(function() btg = e.belt_to_ground_type; nb = e.underground_belt_neighbour end)
    if btg == "input" then
      if nb and nb.valid and nb.unit_number and belt_idx_by_un[nb.unit_number] then
        uf_union(i, belt_idx_by_un[nb.unit_number])
      end
    elseif btg == "output" and (dx ~= 0 or dy ~= 0) then
      local tx, ty = math.floor(e.position.x), math.floor(e.position.y)
      local ni = by_tile[tkey(tx + dx, ty + dy)]
      if ni and ni ~= i and belts[ni].direction ~= opp then
        uf_union(i, ni)
      end
    end
  elseif e.type == "transport-belt" and (dx ~= 0 or dy ~= 0) then
    local tx, ty = math.floor(e.position.x), math.floor(e.position.y)
    local ni = by_tile[tkey(tx + dx, ty + dy)]
    if ni and ni ~= i and belts[ni].direction ~= opp then
      local ne = belts[ni]
      local ok_conn = true
      if ne.type == "underground-belt" then
        local nbtg = nil
        pcall(function() nbtg = ne.belt_to_ground_type end)
        -- A belt entering an underground input from the front or side: only allow same-direction input entry
        -- (side-loading into underground output/input hood is still physically connected on the open side).
        if nbtg == "input" and ne.direction == opp then ok_conn = false end
      elseif ne.type == "splitter" then
        -- Splitter only accepts inputs from the rear in its own direction
        if ne.direction ~= e.direction then ok_conn = false end
      end
      if ok_conn then uf_union(i, ni) end
    end
  elseif e.type == "splitter" and (dx ~= 0 or dy ~= 0) then
    local x0, y0, x1, y1 = belt_tiles(e)
    for ty = y0, y1 do
      for tx = x0, x1 do
        local ni = by_tile[tkey(tx + dx, ty + dy)]
        if ni and ni ~= i and belts[ni].direction ~= opp then
          uf_union(i, ni)
        end
      end
    end
  end
end

-- Determine which components to inspect (seed mode filters to components touching seed_pos +- seed_radius)
local allowed_roots = nil
if seed_pos then
  allowed_roots = {}
  local sx0 = math.floor(seed_pos.x - seed_radius)
  local sx1 = math.floor(seed_pos.x + seed_radius)
  local sy0 = math.floor(seed_pos.y - seed_radius)
  local sy1 = math.floor(seed_pos.y + seed_radius)
  for ty = sy0, sy1 do
    for tx = sx0, sx1 do
      local bi = by_tile[tkey(tx, ty)]
      if bi then allowed_roots[uf_find(bi)] = true end
    end
  end
end

local comp_members = {}
local root_to_cid = {}
local tile_to_cid = {}
local cid_count = 0

for i = 1, #belts do
  local r = uf_find(i)
  if not allowed_roots or allowed_roots[r] then
    local cid = root_to_cid[r]
    if not cid then
      cid_count = cid_count + 1
      cid = cid_count
      root_to_cid[r] = cid
      comp_members[cid] = {}
    end
    local m = comp_members[cid]
    m[#m + 1] = i
    local x0, y0, x1, y1 = belt_tiles(belts[i])
    for ty = y0, y1 do
      for tx = x0, x1 do
        tile_to_cid[tkey(tx, ty)] = cid
      end
    end
  end
end

if cid_count == 0 then
  return {
    ok = true,
    surface = surface.name,
    belts_scanned = #belts,
    lines_total = 0,
    lines_returned = 0,
    summary = {
      lines_total = 0,
      lines_with_anomalies = 0,
      stray_or_orphan_items = 0,
      miswired_consumers = 0,
      dead_feeder_lines = 0,
    },
    lines = MCP.arr({}),
    hints = MCP.arr({ seed_pos and "No own-force belt found at seed position." or "No own-force belts found in scan area." }),
  }
end

-- Compute aggregate bbox of selected components so producer/consumer entity lookup is bounded
local agg_min_x, agg_min_y = 1e9, 1e9
local agg_max_x, agg_max_y = -1e9, -1e9
local comps = {}
for cid = 1, cid_count do
  local mem = comp_members[cid]
  local min_x, min_y, max_x, max_y = 1e9, 1e9, -1e9, -1e9
  local obs_items = {}
  local tiles_list = {}
  local tile_cnt = 0
  local min_belt_speed = nil
  local min_belt_name = nil
  for _, bi in ipairs(mem) do
    local e = belts[bi]
    pcall(function()
      local bspd = e.prototype and e.prototype.belt_speed
      if bspd and bspd > 0 and (not min_belt_speed or bspd < min_belt_speed) then
        min_belt_speed = bspd
        min_belt_name = e.name
      end
    end)
    local x0, y0, x1, y1 = belt_tiles(e)
    if x0 < min_x then min_x = x0 end
    if y0 < min_y then min_y = y0 end
    if x1 + 1 > max_x then max_x = x1 + 1 end
    if y1 + 1 > max_y then max_y = y1 + 1 end
    for ty = y0, y1 do
      for tx = x0, x1 do
        tile_cnt = tile_cnt + 1
        if #tiles_list < 200 then
          tiles_list[#tiles_list + 1] = { x = tx + 0.5, y = ty + 0.5 }
        end
      end
    end
    local max_l = (e.type == "splitter") and 4 or 2
    local pos = MCP.P(e.position)
    for li = 1, max_l do
      pcall(function()
        local line = e.get_transport_line(li)
        if line and line.valid and #line > 0 then
          local lmap = MCP.contents(line)
          if lmap then
            local lane_name = (li % 2 == 1) and "left" or "right"
            for iname, cnt in pairs(lmap) do
              if cnt > 0 then
                local rec = obs_items[iname]
                if not rec then
                  rec = { count = 0, tiles = 0, lanes = { left = 0, right = 0 }, sample_pos = pos }
                  obs_items[iname] = rec
                end
                rec.count = rec.count + cnt
                rec.tiles = rec.tiles + 1
                rec.lanes[lane_name] = rec.lanes[lane_name] + cnt
              end
            end
          end
        end
      end)
    end
  end
  if min_x < agg_min_x then agg_min_x = min_x end
  if min_y < agg_min_y then agg_min_y = min_y end
  if max_x > agg_max_x then agg_max_x = max_x end
  if max_y > agg_max_y then agg_max_y = max_y end

  comps[cid] = {
    cid = cid,
    entity_count = #mem,
    tile_count = tile_cnt,
    bbox = { left_top = { x = min_x, y = min_y }, right_bottom = { x = max_x, y = max_y } },
    sample_position = MCP.P(belts[mem[1]].position),
    tiles = tiles_list,
    observed_items = obs_items,
    producers = {},          -- list of producer records (capped at sample_limit * 2)
    producer_seen = {},      -- unit_number dedupe
    producer_total = 0,
    active_producer_total = 0,
    depleted_producer_total = 0,
    produced_items_active = {},  -- [item] = count of active producers/chests supplying it
    produced_items_all = {},     -- [item] = count of any producers (including depleted/idle)
    consumers = {},          -- list of consumer records
    consumer_seen = {},
    consumer_total = 0,
    starved_consumer_total = 0,
    expected_items = {},     -- [item] = count
    accepts_fuel = false,
    accepts_ammo = false,
    has_generic_sink = false, -- chest / belt transfer sink
    miswired_consumers = {},
    min_belt_speed = min_belt_speed or 0.03125,
    min_belt_name = min_belt_name or "transport-belt",
    item_demand_per_min = {},
    item_consumer_count = {},
    item_starved_count = {},
    item_sample_machine = {},
    furnace_recipe_seen = nil,
    idle_furnace_speed_sum = 0,
    idle_furnace_count = 0,
    idle_furnace_sample_name = nil,
  }
end

local STARVED_ST = {
  [defines.entity_status.item_ingredient_shortage] = true,
  [defines.entity_status.no_ingredients] = true,
  [defines.entity_status.missing_science_packs] = true,
  [defines.entity_status.no_fuel] = true,
}

local DEPLETED_ST = {
  [defines.entity_status.no_minable_resources] = true,
  [defines.entity_status.no_recipe] = true,
  [defines.entity_status.disabled_by_control_behavior] = true,
  [defines.entity_status.disabled_by_script] = true,
  [defines.entity_status.marked_for_deconstruction] = true,
}

local function item_is_fuel(iname)
  local ok, res = pcall(function()
    local ip = prototypes.item[iname]
    return ip and (ip.fuel_value or 0) > 0
  end)
  return ok and res == true
end

local function item_is_ammo(iname)
  local ok, res = pcall(function()
    local ip = prototypes.item[iname]
    return ip and ip.type == "ammo"
  end)
  return ok and res == true
end

local function add_producer(comp, ent, source_kind, items_list, active, status_str)
  local uid = ent and ent.unit_number or 0
  local dedupe_key = tostring(uid) .. ":" .. source_kind
  if uid ~= 0 and comp.producer_seen[dedupe_key] then return end
  if uid ~= 0 then comp.producer_seen[dedupe_key] = true end
  comp.producer_total = comp.producer_total + 1
  if active then
    comp.active_producer_total = comp.active_producer_total + 1
  else
    comp.depleted_producer_total = comp.depleted_producer_total + 1
  end
  for _, iname in ipairs(items_list) do
    comp.produced_items_all[iname] = (comp.produced_items_all[iname] or 0) + 1
    if active then
      comp.produced_items_active[iname] = (comp.produced_items_active[iname] or 0) + 1
    end
  end
  if #comp.producers < sample_limit then
    comp.producers[#comp.producers + 1] = {
      unit_number = (uid ~= 0) and uid or nil,
      name = ent and ent.name or source_kind,
      type = ent and ent.type or source_kind,
      source_kind = source_kind,
      position = ent and MCP.P(ent.position) or nil,
      status = status_str,
      active = active,
      items = MCP.arr(items_list),
    }
  end
end

local function add_consumer(comp, dt, ins_pos)
  local dty = dt.type
  local uid = dt.unit_number or 0
  if uid ~= 0 and comp.consumer_seen[uid] then return end
  if uid ~= 0 then comp.consumer_seen[uid] = true end
  comp.consumer_total = comp.consumer_total + 1

  if dty == "container" or dty == "logistic-container" or dty == "infinity-container" or dty == "cargo-wagon" then
    comp.has_generic_sink = true
    if #comp.consumers < sample_limit then
      comp.consumers[#comp.consumers + 1] = {
        unit_number = uid ~= 0 and uid or nil,
        name = dt.name,
        type = dty,
        position = MCP.P(dt.position),
        sink_kind = "container",
      }
    end
    return
  end

  local expected = {}
  local exp_set = {}
  local acc_fuel = false
  local acc_ammo = false
  local recipe_name = nil
  local is_starved = (dt.status ~= nil and STARVED_ST[dt.status] == true)
  if is_starved then comp.starved_consumer_total = comp.starved_consumer_total + 1 end

  if dt.burner then
    acc_fuel = true
    comp.accepts_fuel = true
  end
  if dty == "ammo-turret" or dty == "artillery-turret" then
    acc_ammo = true
    comp.accepts_ammo = true
  elseif dty == "lab" then
    pcall(function()
      for _, nm in pairs(dt.prototype.lab_inputs or {}) do
        if not exp_set[nm] then
          exp_set[nm] = true
          expected[#expected + 1] = nm
          comp.expected_items[nm] = (comp.expected_items[nm] or 0) + 1
        end
      end
    end)
  elseif dty == "assembling-machine" or dty == "rocket-silo" or dty == "furnace" then
    pcall(function()
      local r = dt.get_recipe()
      if not r and dty == "furnace" then r = dt.previous_recipe end
      if r then
        recipe_name = r.name
        if dty == "furnace" and not comp.furnace_recipe_seen then
          comp.furnace_recipe_seen = r
        end
        local cpm = (r.energy and r.energy > 0 and (dt.crafting_speed or 0) > 0)
          and ((dt.crafting_speed / r.energy) * 60.0)
          or 0
        for _, ing in pairs(r.ingredients or {}) do
          if (ing.type or "item") == "item" and ing.name then
            if not exp_set[ing.name] then
              exp_set[ing.name] = true
              expected[#expected + 1] = ing.name
              comp.expected_items[ing.name] = (comp.expected_items[ing.name] or 0) + 1
            end
            if cpm > 0 then
              comp.item_demand_per_min[ing.name] = (comp.item_demand_per_min[ing.name] or 0) + (tonumber(ing.amount) or 0) * cpm
              comp.item_consumer_count[ing.name] = (comp.item_consumer_count[ing.name] or 0) + 1
              if is_starved then
                comp.item_starved_count[ing.name] = (comp.item_starved_count[ing.name] or 0) + 1
              end
              if not comp.item_sample_machine[ing.name] then
                comp.item_sample_machine[ing.name] = dt.name
              end
            end
          end
        end
      elseif dty == "furnace" and (dt.crafting_speed or 0) > 0 then
        -- Brand-new / perpetually starved furnace with nil previous_recipe still draws from this belt line!
        comp.idle_furnace_speed_sum = comp.idle_furnace_speed_sum + dt.crafting_speed
        comp.idle_furnace_count = comp.idle_furnace_count + 1
        if not comp.idle_furnace_sample_name then comp.idle_furnace_sample_name = dt.name end
      end
    end)
  end

  local rec = {
    unit_number = uid ~= 0 and uid or nil,
    name = dt.name,
    type = dty,
    position = MCP.P(dt.position),
    inserter_pos = ins_pos,
    recipe = recipe_name,
    status = MCP.status_name(dt),
    starved = is_starved,
    expected_items = MCP.arr(expected),
    _expected_list = expected,
    accepts_fuel = acc_fuel or nil,
    accepts_ammo = acc_ammo or nil,
    _exp_set = exp_set,
  }
  -- Keep all machine consumers with explicit expectations for miswired check; cap serialized output later
  comp.consumers[#comp.consumers + 1] = rec
end

local function machine_produced_items(ent)
  local items = {}
  local seen = {}
  local active = true
  local st = MCP.status_name(ent)
  if ent.status and DEPLETED_ST[ent.status] then active = false end
  pcall(function()
    local r = ent.get_recipe()
    if not r and ent.type == "furnace" then r = ent.previous_recipe end
    if r and r.products then
      for _, pr in pairs(r.products) do
        if (pr.type or "item") == "item" and pr.name and not seen[pr.name] then
          seen[pr.name] = true
          items[#items + 1] = pr.name
        end
      end
    end
  end)
  -- Fallback for electric/stone furnaces with no active recipe yet: inspect output inventory
  if #items == 0 and ent.type == "furnace" then
    pcall(function()
      local inv = ent.get_output_inventory()
      if inv and inv.valid then
        for iname, cnt in pairs(MCP.contents(inv)) do
          if cnt > 0 and not seen[iname] then
            seen[iname] = true
            items[#items + 1] = iname
          end
        end
      end
    end)
  end
  if #items == 0 then active = false end
  return items, active, st
end

local pad_area = { { agg_min_x - 4, agg_min_y - 4 }, { agg_max_x + 4, agg_max_y + 4 } }

-- 1) Mining drills dropping directly onto a belt component
pcall(function()
  local drills = surface.find_entities_filtered({ force = force, type = "mining-drill", area = pad_area })
  for _, dr in ipairs(drills) do
    if dr.valid and (not fair or MCP.can_see(surface, force, dr)) then
      local dp = dr.drop_position
      if dp then
        local cid = tile_to_cid[tkey(math.floor(dp.x), math.floor(dp.y))]
        if cid then
          local items = {}
          local seen = {}
          local depleted = (dr.status == defines.entity_status.no_minable_resources)
          pcall(function()
            local mt = dr.mining_target
            if mt and mt.valid and mt.prototype and mt.prototype.mineable_properties and mt.prototype.mineable_properties.products then
              for _, pr in pairs(mt.prototype.mineable_properties.products) do
                if (pr.type or "item") == "item" and pr.name and not seen[pr.name] then
                  seen[pr.name] = true
                  items[#items + 1] = pr.name
                end
              end
            end
          end)
          -- Fallback: scan small radius under drill if mining_target is nil
          if #items == 0 and not depleted then
            pcall(function()
              local r = (dr.prototype and dr.prototype.mining_drill_radius) or 2.5
              local res = surface.find_entities_filtered({
                type = "resource",
                area = { { dr.position.x - r, dr.position.y - r }, { dr.position.x + r, dr.position.y + r } },
                limit = 4,
              })
              for _, re in ipairs(res) do
                if re.valid and re.prototype and re.prototype.mineable_properties and re.prototype.mineable_properties.products then
                  for _, pr in pairs(re.prototype.mineable_properties.products) do
                    if (pr.type or "item") == "item" and pr.name and not seen[pr.name] then
                      seen[pr.name] = true
                      items[#items + 1] = pr.name
                    end
                  end
                end
              end
            end)
          end
          local active = (not depleted) and (#items > 0) and not (dr.status and DEPLETED_ST[dr.status])
          add_producer(comps[cid], dr, "mining-drill", items, active, MCP.status_name(dr))
        end
      end
    end
  end
end)

-- 2) Inserters dropping onto (producers) or picking from (consumers) belt components
pcall(function()
  local ins_list = surface.find_entities_filtered({ force = force, type = "inserter", area = pad_area })
  for _, ins in ipairs(ins_list) do
    if ins.valid and (not fair or MCP.can_see(surface, force, ins)) then
      local dp = ins.drop_position
      local pp = ins.pickup_position
      local drop_cid = dp and tile_to_cid[tkey(math.floor(dp.x), math.floor(dp.y))] or nil
      local pick_cid = pp and tile_to_cid[tkey(math.floor(pp.x), math.floor(pp.y))] or nil

      -- Producer feeding ONTO drop_cid
      if drop_cid then
        local pt = ins.pickup_target
        if pt and pt.valid and pt.force == force then
          local pty = pt.type
          if pty == "assembling-machine" or pty == "furnace" or pty == "rocket-silo" then
            local items, active, st = machine_produced_items(pt)
            add_producer(comps[drop_cid], pt, pty, items, active, st)
          elseif pty == "container" or pty == "logistic-container" or pty == "infinity-container" or pty == "cargo-wagon" then
            local items = {}
            pcall(function()
              local inv = pt.get_inventory(defines.inventory.chest) or pt.get_inventory(defines.inventory.cargo_wagon)
              if inv and inv.valid then
                for iname, cnt in pairs(MCP.contents(inv)) do
                  if cnt > 0 then items[#items + 1] = iname end
                end
              end
            end)
            add_producer(comps[drop_cid], pt, "chest", items, #items > 0, (#items > 0) and "stocked" or "empty")
          elseif pty == "transport-belt" or pty == "underground-belt" or pty == "splitter" then
            if pick_cid and pick_cid ~= drop_cid then
              -- External belt-to-belt transfer feeder!
              local items = {}
              for iname, _ in pairs(comps[pick_cid].observed_items) do items[#items + 1] = iname end
              add_producer(comps[drop_cid], ins, "belt_transfer", items, #items > 0, "belt_transfer")
            end
          end
        end
      end

      -- Consumer pulling FROM pick_cid
      if pick_cid then
        local dt = ins.drop_target
        if dt and dt.valid and dt.force == force then
          local dty = dt.type
          if dty == "assembling-machine" or dty == "furnace" or dty == "rocket-silo"
            or dty == "lab" or dty == "boiler" or dty == "reactor" or dty == "burner-generator"
            or dty == "ammo-turret" or dty == "artillery-turret"
            or dty == "container" or dty == "logistic-container" or dty == "infinity-container" or dty == "cargo-wagon"
          then
            add_consumer(comps[pick_cid], dt, MCP.P(ins.position))
          elseif dty == "transport-belt" or dty == "underground-belt" or dty == "splitter" then
            if drop_cid and drop_cid ~= pick_cid then
              comps[pick_cid].has_generic_sink = true
              comps[pick_cid].consumer_total = comps[pick_cid].consumer_total + 1
            end
          end
        end
      end
    end
  end
end)

-- 3) Loaders feeding onto or pulling from belt components
pcall(function()
  local loaders = surface.find_entities_filtered({ force = force, type = { "loader", "loader-1x1" }, area = pad_area })
  for _, ld in ipairs(loaders) do
    if ld.valid and (not fair or MCP.can_see(surface, force, ld)) then
      local dx, dy = dir_delta(ld.direction)
      local tx, ty = math.floor(ld.position.x), math.floor(ld.position.y)
      local ltype = nil
      pcall(function() ltype = ld.loader_type end)
      if ltype == "output" then
        local cid = tile_to_cid[tkey(tx + dx, ty + dy)]
        if cid then
          local src = surface.find_entities_filtered({ force = force, position = { tx - dx + 0.5, ty - dy + 0.5 }, limit = 1 })[1]
          if src and src.valid then
            if src.type == "assembling-machine" or src.type == "furnace" or src.type == "rocket-silo" then
              local items, active, st = machine_produced_items(src)
              add_producer(comps[cid], src, "loader:" .. src.type, items, active, st)
            elseif src.type == "container" or src.type == "logistic-container" then
              local items = {}
              pcall(function()
                local inv = src.get_inventory(defines.inventory.chest)
                if inv and inv.valid then
                  for iname, cnt in pairs(MCP.contents(inv)) do if cnt > 0 then items[#items + 1] = iname end end
                end
              end)
              add_producer(comps[cid], src, "loader:chest", items, #items > 0, (#items > 0) and "stocked" or "empty")
            end
          end
        end
      elseif ltype == "input" then
        local cid = tile_to_cid[tkey(tx - dx, ty - dy)]
        if cid then
          local dst = surface.find_entities_filtered({ force = force, position = { tx + dx + 0.5, ty + dy + 0.5 }, limit = 1 })[1]
          if dst and dst.valid then
            add_consumer(comps[cid], dst, MCP.P(ld.position))
          end
        end
      end
    end
  end
end)

-- 4) Evaluate topological anomaly flags per connected belt line
local lines_out = {}
local total_with_anomalies = 0
local total_stray = 0
local total_miswired = 0
local total_dead = 0
local total_overloaded = 0

local function sorted_keys(tbl)
  local ks = {}
  for k, _ in pairs(tbl) do ks[#ks + 1] = k end
  table.sort(ks)
  return ks
end

for cid = 1, cid_count do
  local comp = comps[cid]
  local active_prod_items = sorted_keys(comp.produced_items_active)
  local all_prod_items = sorted_keys(comp.produced_items_all)

  -- Anomaly A: stray_or_orphan_item (observed item on belt has 0 active upstream producers on this line)
  local stray_items = {}
  for iname, obs in pairs(comp.observed_items) do
    if (comp.produced_items_active[iname] or 0) == 0 then
      stray_items[#stray_items + 1] = {
        item = iname,
        count = obs.count,
        tiles = obs.tiles,
        lanes = obs.lanes,
        sample_pos = obs.sample_pos,
        had_depleted_producer = (comp.produced_items_all[iname] or 0) > 0,
        reason = (comp.produced_items_all[iname] or 0) > 0
          and "0 active upstream producers (upstream producer depleted/idle — leftover stock only)"
          or "0 upstream producers on this connected belt line — leftover contamination, NOT a real supply trunk!",
      }
    end
  end
  table.sort(stray_items, function(a, b) return a.count > b.count end)

  -- Anomaly B: miswired_consumer (downstream consumer expects X, but line's upstream producers only output Y with 0 overlap)
  local miswired = {}
  local has_known_prod = (#all_prod_items > 0)
  for _, con in ipairs(comp.consumers) do
    if con._exp_set and (next(con._exp_set) ~= nil or con.accepts_fuel or con.accepts_ammo) then
      local matched = false
      for _, pitem in ipairs(all_prod_items) do
        if con._exp_set[pitem] then matched = true; break end
        if con.accepts_fuel and item_is_fuel(pitem) then matched = true; break end
        if con.accepts_ammo and item_is_ammo(pitem) then matched = true; break end
      end
      if not matched and (has_known_prod or #stray_items > 0) then
        -- Check whether the belt only has stray/foreign items with zero real upstream supply for this consumer
        if #miswired < sample_limit then
          local exp_labels = {}
          local raw_exp = (type(con._expected_list) == "table") and con._expected_list
            or ((type(con.expected_items) == "table") and con.expected_items or nil)
          if raw_exp then
            for _, ei in ipairs(raw_exp) do
              if type(ei) == "string" and ei ~= "" then exp_labels[#exp_labels + 1] = ei end
            end
          end
          if con.accepts_fuel then exp_labels[#exp_labels + 1] = "fuel" end
          if con.accepts_ammo then exp_labels[#exp_labels + 1] = "ammo" end
          local exp_desc = (#exp_labels > 0) and table.concat(exp_labels, "/") or "compatible items"
          local prod_desc = (type(all_prod_items) == "table" and #all_prod_items > 0)
            and table.concat(all_prod_items, "/") or "incompatible items"
          miswired[#miswired + 1] = {
            unit_number = con.unit_number,
            name = con.name,
            type = con.type,
            recipe = con.recipe,
            status = con.status,
            position = con.position,
            inserter_pos = con.inserter_pos,
            expected_items = con.expected_items,
            line_produced_items = MCP.arr(all_prod_items),
            reason = has_known_prod
              and string.format("Consumer expects %s, but upstream producers on this belt line only output %s",
                exp_desc, prod_desc)
              or "Consumer is tapped onto a belt line with 0 active upstream producers (only stray/orphan items present)",
          }
        end
      end
    end
  end

  -- Anomaly C: dead_feeder_line (0 active upstream producers OR 0 downstream consumers)
  local dead_feeder = nil
  if comp.active_producer_total == 0 or comp.consumer_total == 0 then
    local kind = (comp.active_producer_total == 0 and comp.consumer_total == 0) and "orphan_unconnected"
      or (comp.active_producer_total == 0) and "no_active_producers"
      or "no_downstream_consumers"
    dead_feeder = {
      kind = kind,
      tile_count = comp.tile_count,
      entity_count = comp.entity_count,
      depleted_producers = comp.depleted_producer_total,
      bbox = comp.bbox,
      deconstruct_area = comp.bbox,
      sample_position = comp.sample_position,
    }
  end

  -- Attribute never-fed idle furnaces on this belt line to the smelting recipe active on sibling furnaces (or observed smeltable ore)
  if comp.idle_furnace_count > 0 and comp.idle_furnace_speed_sum > 0 then
    pcall(function()
      local fr = comp.furnace_recipe_seen
      if not fr then
        local smelt_map = { ["iron-ore"] = "iron-plate", ["copper-ore"] = "copper-plate", ["stone"] = "stone-brick", ["iron-plate"] = "steel-plate" }
        for ore_n, rec_n in pairs(smelt_map) do
          if comp.observed_items[ore_n] or (comp.produced_items_all[ore_n] or 0) > 0 then
            fr = prototypes.recipe[rec_n]
            if fr then break end
          end
        end
      end
      if fr and fr.energy and fr.energy > 0 then
        local cpm_total = (comp.idle_furnace_speed_sum / fr.energy) * 60.0
        for _, ing in pairs(fr.ingredients or {}) do
          if (ing.type or "item") == "item" and ing.name then
            comp.item_demand_per_min[ing.name] = (comp.item_demand_per_min[ing.name] or 0) + (tonumber(ing.amount) or 0) * cpm_total
            comp.item_consumer_count[ing.name] = (comp.item_consumer_count[ing.name] or 0) + comp.idle_furnace_count
            comp.item_starved_count[ing.name] = (comp.item_starved_count[ing.name] or 0) + comp.idle_furnace_count
            if not comp.item_sample_machine[ing.name] then
              comp.item_sample_machine[ing.name] = comp.idle_furnace_sample_name or "furnace"
            end
          end
        end
      end
    end)
  end

  -- Anomaly D: overloaded_belt_line (consumers attached to this connected belt line demand > belt/lane capacity!)
  -- Dynamically computes exact belt speed (yellow 900/450, red 1800/900, blue 2700/1350, turbo 3600/1800)
  -- and single-lane (shared/mixed belt like ore+coal) vs dual-lane capacity to catch rows that can NEVER reach 100%!
  local overloaded_items = {}
  local full_belt_cap = (comp.min_belt_speed or 0.03125) * 480.0 * 60.0
  local half_belt_cap = full_belt_cap * 0.5
  local obs_distinct = 0
  for _, _ in pairs(comp.observed_items) do obs_distinct = obs_distinct + 1 end
  for iname, dem in pairs(comp.item_demand_per_min) do
    local c_cnt = comp.item_consumer_count[iname] or 0
    local s_cnt = comp.item_starved_count[iname] or 0
    local obs = comp.observed_items[iname]
    local single_lane = (obs_distinct >= 2)
      or (comp.accepts_fuel and not item_is_fuel(iname))
      or (obs ~= nil and (obs.lanes.left == 0 or obs.lanes.right == 0))
    local lanes_used = single_lane and 1 or 2
    local cap = single_lane and half_belt_cap or full_belt_cap
    if c_cnt >= 2 and dem > cap * 1.05 and (s_cnt >= 2 or dem > cap * 1.35) then
      local per_m = dem / math.max(1, c_cnt)
      local max_sup = (per_m > 0) and math.floor(cap / per_m) or 0
      local util_cap = MCP.round((cap / dem) * 100.0, 1)
      local next_tier = (comp.min_belt_name == "transport-belt") and "fast-transport-belt"
        or (comp.min_belt_name == "fast-transport-belt") and "express-transport-belt"
        or (comp.min_belt_name == "express-transport-belt") and "turbo-transport-belt"
        or nil
      overloaded_items[#overloaded_items + 1] = {
        item = iname,
        bottleneck_belt_tier = comp.min_belt_name,
        lanes_used = lanes_used,
        belt_capacity_per_min = MCP.round(cap, 1),
        consumer_demand_per_min = MCP.round(dem, 1),
        consumer_count = c_cnt,
        starved_consumers = s_cnt,
        sample_consumer = comp.item_sample_machine[iname],
        max_consumers_supported = max_sup,
        utilization_cap_pct = util_cap,
        recommendation = next_tier
          and string.format(
            "%d %s demand %.0f/m '%s' from ONE %d-lane %s (cap %.0f/m -> max %d machines, %.1f%% efficiency ceiling!). Upgrade this belt line to '%s' via ai_order_upgrade OR split consumers across 2 parallel input lanes!",
            c_cnt, tostring(comp.item_sample_machine[iname] or "machines"), dem, iname, lanes_used, comp.min_belt_name, cap, max_sup, util_cap, next_tier
          )
          or string.format(
            "%d %s demand %.0f/m '%s' from ONE %d-lane %s (cap %.0f/m -> max %d machines, %.1f%% efficiency ceiling!). Split consumers across 2 parallel input lanes!",
            c_cnt, tostring(comp.item_sample_machine[iname] or "machines"), dem, iname, lanes_used, comp.min_belt_name, cap, max_sup, util_cap
          ),
      }
    end
  end
  table.sort(overloaded_items, function(a, b) return a.consumer_demand_per_min > b.consumer_demand_per_min end)

  local anomaly_score = (#miswired * 100) + (#overloaded_items * 80) + (#stray_items * 20) + (dead_feeder and 5 or 0)
  local has_anomaly = (#miswired > 0) or (#overloaded_items > 0) or (#stray_items > 0) or (dead_feeder ~= nil)
  if has_anomaly then total_with_anomalies = total_with_anomalies + 1 end
  total_stray = total_stray + #stray_items
  total_miswired = total_miswired + #miswired
  total_overloaded = total_overloaded + #overloaded_items
  if dead_feeder then total_dead = total_dead + 1 end

  if (not anomalies_only) or has_anomaly then
    -- Trim consumer samples for output (strip internal _exp_set)
    local con_samples = {}
    for ci = 1, math.min(#comp.consumers, sample_limit) do
      local c = comp.consumers[ci]
      con_samples[#con_samples + 1] = {
        unit_number = c.unit_number,
        name = c.name,
        type = c.type,
        position = c.position,
        inserter_pos = c.inserter_pos,
        recipe = c.recipe,
        status = c.status,
        starved = c.starved,
        sink_kind = c.sink_kind,
        expected_items = c.expected_items,
      }
    end
    local flags = {}
    if #stray_items > 0 then flags[#flags + 1] = "stray_or_orphan_item" end
    if #miswired > 0 then flags[#flags + 1] = "miswired_consumer" end
    if #overloaded_items > 0 then flags[#flags + 1] = "overloaded_belt_line" end
    if dead_feeder then flags[#flags + 1] = "dead_feeder_line" end

    lines_out[#lines_out + 1] = {
      _score = anomaly_score,
      line_id = cid,
      tile_count = comp.tile_count,
      entity_count = comp.entity_count,
      bbox = comp.bbox,
      sample_position = comp.sample_position,
      tiles = (include_tiles or (dead_feeder ~= nil and comp.tile_count <= 64)) and MCP.arr(comp.tiles) or nil,
      upstream_producers = {
        total = comp.producer_total,
        active = comp.active_producer_total,
        depleted_or_idle = comp.depleted_producer_total,
        active_items = MCP.arr(active_prod_items),
        all_items = MCP.arr(all_prod_items),
        samples = MCP.arr(comp.producers),
      },
      downstream_consumers = {
        total = comp.consumer_total,
        starved = comp.starved_consumer_total,
        expected_items = MCP.arr(sorted_keys(comp.expected_items)),
        samples = MCP.arr(con_samples),
      },
      observed_items = comp.observed_items,
      anomaly_flags = MCP.arr(flags),
      stray_or_orphan_items = (#stray_items > 0) and MCP.arr(stray_items) or nil,
      miswired_consumers = (#miswired > 0) and MCP.arr(miswired) or nil,
      overloaded_belt_lines = (#overloaded_items > 0) and MCP.arr(overloaded_items) or nil,
      dead_feeder_line = dead_feeder,
    }
  end
end

table.sort(lines_out, function(a, b)
  if a._score ~= b._score then return a._score > b._score end
  return a.tile_count > b.tile_count
end)

local truncated_lines = (#lines_out > max_lines)
while #lines_out > max_lines do table.remove(lines_out) end
for i = 1, #lines_out do lines_out[i]._score = nil end

local hints = {}
if total_miswired > 0 then
  hints[#hints + 1] = string.format("%d miswired consumer(s) tapped onto belt line(s) whose upstream producers output incompatible items -> reroute feed or remove dead tap!", total_miswired)
end
if total_stray > 0 then
  hints[#hints + 1] = string.format("%d stray/orphan item type(s) sitting on belt line(s) with 0 active upstream producers -> NOT a live supply trunk; flush with ai_flush_belt!", total_stray)
end
if total_overloaded > 0 then
  hints[#hints + 1] = string.format("%d belt line(s) are THROUGHPUT-OVERLOADED (downstream furnaces/assemblers demand more items/min than the belt tier/lane can physically carry!) -> upgrade belt tier via ai_order_upgrade or split into parallel lanes!", total_overloaded)
end
if total_dead > 0 then
  hints[#hints + 1] = string.format("%d dead/unconnected feeder line(s) with 0 active producers or 0 consumers -> inspect `dead_feeder_line.deconstruct_area` to retire obsolete belts.", total_dead)
end

return {
  ok = true,
  surface = surface.name,
  mode = seed_pos and "seed_position" or (area and "area" or "surface"),
  belts_scanned = #belts,
  truncated = (#raw > MAX_SCAN or truncated_lines) or nil,
  lines_total = cid_count,
  lines_returned = #lines_out,
  summary = {
    lines_total = cid_count,
    lines_with_anomalies = total_with_anomalies,
    stray_or_orphan_items = total_stray,
    miswired_consumers = total_miswired,
    overloaded_belt_lines = total_overloaded,
    dead_feeder_lines = total_dead,
  },
  lines = MCP.arr(lines_out),
  hints = MCP.arr(hints),
}
