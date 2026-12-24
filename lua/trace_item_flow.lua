-- trace_item_flow: End-to-end physical item-flow graph tracer for a single item.
-- Strictly zero-cheat / fair-play: own-force & charted/visible entities only.
-- Maps: producers -> output inserters -> multi-hop belts/splitters/undergrounds/transfer inserters ->
-- legitimate consumers, mall/storage chests, hijacks/diversions, inventory hotspots & exact target breakpoints.
local surface = MCP.surface(args)
local force = MCP.force(args)
local fair = args._fair_play == true

local item = args.item or args.product or args.name
if type(item) ~= "string" or item == "" then
  MCP.err("trace_item_flow requires `item`, e.g. 'inserter' or 'electronic-circuit'")
end
if not prototypes.item[item] then
  MCP.err("unknown item prototype '" .. item .. "' (trace_item_flow traces solid items)")
end

local max_steps = math.max(16, math.min(320, math.floor(tonumber(args.max_steps) or 160)))
local max_hops = math.max(1, math.min(8, math.floor(tonumber(args.max_hops) or 4)))

local BELT_TYPES = {
  ["transport-belt"] = true,
  ["underground-belt"] = true,
  ["splitter"] = true,
  ["loader"] = true,
  ["loader-1x1"] = true,
  ["lane-splitter"] = true,
}
local CHEST_TYPES = {
  ["container"] = true,
  ["logistic-container"] = true,
  ["linked-container"] = true,
  ["cargo-wagon"] = true,
}
local CRAFT_TYPES = {
  ["assembling-machine"] = true,
  ["furnace"] = true,
  ["rocket-silo"] = true,
}

local function ekey(e)
  return e.unit_number or (e.name .. "@" .. tostring(MCP.round(e.position.x, 2)) .. "," .. tostring(MCP.round(e.position.y, 2)))
end

local function can_see(e)
  if not e or not e.valid then return false end
  if e.force ~= force then return false end
  if fair and not MCP.can_see(surface, force, e) then return false end
  return true
end

local function item_count_in_inv(inv, item_name)
  if not inv or not inv.valid then return 0 end
  local ok, n = pcall(function() return inv.get_item_count(item_name) end)
  return (ok and type(n) == "number") and n or 0
end

local function entity_bar(e)
  local bar = nil
  pcall(function()
    local inv = nil
    if e.type == "container" or e.type == "logistic-container" then
      inv = e.get_inventory(defines.inventory.chest)
    elseif e.type == "cargo-wagon" then
      inv = e.get_inventory(defines.inventory.cargo_wagon)
    end
    if inv and inv.valid and inv.supports_bar() then
      local b = inv.get_bar()
      if b <= #inv then bar = b - 1 end
    end
  end)
  return bar
end

local function entity_item_count(e, item_name)
  local tot = 0
  pcall(function()
    if CHEST_TYPES[e.type] then
      local inv = e.get_inventory(defines.inventory.chest) or e.get_inventory(defines.inventory.cargo_wagon)
      tot = item_count_in_inv(inv, item_name)
    elseif e.type == "assembling-machine" or e.type == "furnace" or e.type == "rocket-silo" then
      tot = item_count_in_inv(e.get_output_inventory(), item_name)
    elseif BELT_TYPES[e.type] then
      local tl = MCP.read_transport_lines(e)
      if tl and tl.total_items and tl.total_items[item_name] then
        tot = tl.total_items[item_name]
      end
    end
  end)
  return tot
end

local function inserter_allows_item(ins, item_name)
  local ok, allowed, flist, fmode = pcall(function()
    local uf = ins.use_filters
    local fm = ins.inserter_filter_mode or "whitelist"
    local fs = {}
    local fset = {}
    local n = ins.filter_slot_count or 0
    for i = 1, n do
      local f = ins.get_filter(i)
      if f and f.name then
        fs[#fs + 1] = f.name
        fset[f.name] = true
      end
    end
    if not uf or #fs == 0 then
      return true, fs, fm
    end
    if fm == "blacklist" then
      return not fset[item_name], fs, fm
    end
    return fset[item_name] == true, fs, fm
  end)
  if not ok then return true, {}, "whitelist" end
  return allowed, flist, fmode
end

local function entity_legitimately_consumes(e, item_name)
  if not e or not e.valid then return false, nil end
  local t = e.type
  if CRAFT_TYPES[t] then
    local ok, rec = pcall(function() return e.get_recipe() end)
    if ok and rec and rec.ingredients then
      for _, ing in ipairs(rec.ingredients) do
        if ing.type ~= "fluid" and ing.name == item_name then
          return true, "recipe:" .. rec.name
        end
      end
    end
    -- Also allow fuel into burner furnaces (Factorio 2.0/2.1 compatible fuel_categories)
    if e.burner then
      local ip = prototypes.item[item_name]
      if ip and ip.fuel_value and ip.fuel_value > 0 then
        local ok_c, cats = pcall(function() return e.prototype.burner_prototype and e.prototype.burner_prototype.fuel_categories end)
        if ok_c and type(cats) == "table" then
          local fset = MCP.item_fuel_categories(ip)
          for fc, _ in pairs(fset) do
            if cats[fc] then return true, "fuel" end
          end
        end
      end
    end
    return false, (ok and rec) and ("recipe:" .. rec.name) or "no_recipe"
  elseif t == "lab" then
    local ok, wants = pcall(function()
      for _, inp in ipairs(e.prototype.lab_inputs or {}) do
        if inp == item_name then return true end
      end
      return false
    end)
    return ok and wants, "lab"
  elseif t == "boiler" or t == "burner-generator" or t == "reactor" or t == "locomotive" then
    local ip = prototypes.item[item_name]
    if ip and ip.fuel_value and ip.fuel_value > 0 then
      local ok, cats = pcall(function() return e.prototype.burner_prototype and e.prototype.burner_prototype.fuel_categories end)
      if ok and type(cats) == "table" then
        local fset = MCP.item_fuel_categories(ip)
        for fc, _ in pairs(fset) do
          if cats[fc] then return true, "fuel" end
        end
      end
    end
    return false, t
  elseif t == "ammo-turret" then
    local ip = prototypes.item[item_name]
    if ip and ip.type == "ammo" then return true, "ammo" end
    return false, "ammo-turret"
  end
  return false, t
end

-- Production/consumption 1m stats
local prod_1m, cons_1m = 0, 0
pcall(function()
  local st = force.get_item_production_statistics(surface)
  local p1m = defines.flow_precision_index.one_minute
  prod_1m = MCP.round(st.get_flow_count({ name = { name = item, quality = "normal" }, category = "input", precision_index = p1m, count = false }) or 0, 2)
  cons_1m = MCP.round(st.get_flow_count({ name = { name = item, quality = "normal" }, category = "output", precision_index = p1m, count = false }) or 0, 2)
end)

-- 1. Find all own-force producers of `item`
local all_machines = surface.find_entities_filtered({
  force = force,
  type = { "assembling-machine", "furnace", "mining-drill", "rocket-silo" },
})
local producer_ents = {}
local expected_consumer_ents = {}

for _, e in ipairs(all_machines) do
  if can_see(e) then
    local produces = false
    if e.type == "mining-drill" then
      pcall(function()
        local mt = e.mining_target
        if mt and mt.valid then
          local mp = mt.prototype and mt.prototype.mineable_properties
          if mp and mp.products then
            for _, pr in ipairs(mp.products) do
              if pr.name == item then produces = true break end
            end
          elseif mt.name == item then
            produces = true
          end
        end
      end)
    else
      pcall(function()
        local rec = e.get_recipe()
        if not rec and e.type == "furnace" then rec = e.previous_recipe end
        if rec then
          for _, pr in ipairs(rec.products or {}) do
            if pr.name == item then produces = true break end
          end
          for _, ing in ipairs(rec.ingredients or {}) do
            if ing.type ~= "fluid" and ing.name == item then
              expected_consumer_ents[#expected_consumer_ents + 1] = e
              break
            end
          end
        end
      end)
    end
    if produces then
      producer_ents[#producer_ents + 1] = e
    end
  end
end

-- Also include labs if `item` is a science pack (tool)
pcall(function()
  local ip = prototypes.item[item]
  if ip and ip.type == "tool" then
    local labs = surface.find_entities_filtered({ force = force, type = "lab" })
    for _, lb in ipairs(labs) do
      if can_see(lb) then
        local ok_c = entity_legitimately_consumes(lb, item)
        if ok_c then expected_consumer_ents[#expected_consumer_ents + 1] = lb end
      end
    end
  end
end)

-- Graph state for multi-hop BFS
local visited_belts = {}      -- key -> { ent, hop, depth, via }
local visited_chests = {}     -- key -> { ent, hop, count, bar, via }
local visited_consumers = {}  -- key -> { ent, hop, role, via }
local visited_inserters = {}  -- key -> true (prevent infinite inserter cycles)
local belt_queue = {}
local bq_head = 1
local hijacks = {}
local unpaired_ugs = {}
local blocked_splitters = {}
local terminal_dead_ends = {}
local dropped_on_ground_list = {}
local producers_out = {}

local function enqueue_belt(b, hop, depth, via)
  if not b or not b.valid or not BELT_TYPES[b.type] or not can_see(b) then return end
  local k = ekey(b)
  if visited_belts[k] then return end
  visited_belts[k] = { ent = b, hop = hop, depth = depth, via = via }
  belt_queue[#belt_queue + 1] = { ent = b, hop = hop, depth = depth, via = via }
end

local function record_chest(ch, hop, via)
  local k = ekey(ch)
  if not visited_chests[k] then
    visited_chests[k] = {
      unit_number = ch.unit_number,
      name = ch.name,
      type = ch.type,
      position = MCP.P(ch.position),
      count = entity_item_count(ch, item),
      bar = entity_bar(ch),
      hop = hop,
      via = via,
    }
  end
end

local function record_consumer(cons, hop, role, via)
  local k = ekey(cons)
  if not visited_consumers[k] then
    local rec_name = nil
    pcall(function() local r = cons.get_recipe(); if r then rec_name = r.name end end)
    visited_consumers[k] = {
      unit_number = cons.unit_number,
      name = cons.name,
      type = cons.type,
      position = MCP.P(cons.position),
      status = MCP.status_name(cons),
      recipe = rec_name,
      role = role,
      hop = hop,
      via = via,
    }
  end
end

-- Analyze each producer's output inserters and seed the BFS
for _, prod in ipairs(producer_ents) do
  local bb = prod.bounding_box
  local out_count = entity_item_count(prod, item)
  local finished = nil
  pcall(function() finished = prod.products_finished end)
  local p_flags = {}
  local out_ins_list = {}

  if prod.type == "mining-drill" then
    local dt = nil
    pcall(function() dt = prod.drop_target end)
    local dp = nil
    pcall(function() dp = prod.drop_position end)
    if dt and dt.valid then
      if BELT_TYPES[dt.type] then
        enqueue_belt(dt, 0, 0, "drill:" .. tostring(prod.unit_number))
      elseif CHEST_TYPES[dt.type] then
        record_chest(dt, 0, "drill:" .. tostring(prod.unit_number))
      else
        local ok_c, role = entity_legitimately_consumes(dt, item)
        if ok_c then record_consumer(dt, 0, role, "drill:" .. tostring(prod.unit_number)) end
      end
    else
      p_flags[#p_flags + 1] = "dropped_on_ground"
    end
    producers_out[#producers_out + 1] = {
      unit_number = prod.unit_number,
      name = prod.name,
      position = MCP.P(prod.position),
      status = MCP.status_name(prod),
      drop_position = dp and MCP.P(dp) or nil,
      drop_target = dt and dt.valid and { unit_number = dt.unit_number, name = dt.name, type = dt.type, position = MCP.P(dt.position) } or nil,
      flags = (#p_flags > 0) and MCP.arr(p_flags) or nil,
    }
  else
    local near_ins = surface.find_entities_filtered({
      force = force,
      type = "inserter",
      area = {
        { bb.left_top.x - 2.6, bb.left_top.y - 2.6 },
        { bb.right_bottom.x + 2.6, bb.right_bottom.y + 2.6 },
      },
    })
    for _, ins in ipairs(near_ins) do
      if can_see(ins) then
        local pt = nil
        pcall(function() pt = ins.pickup_target end)
        if pt == prod then
          local dt, dp = nil, nil
          pcall(function() dt = ins.drop_target end)
          pcall(function() dp = ins.drop_position end)
          local allowed, flist, fmode = inserter_allows_item(ins, item)
          local jam = MCP.inspect_inserter_jam(ins)
          local ins_st = MCP.status_name(ins)
          local iflags = {}
          if ins_st == "no_power" or ins_st == "no_fuel" then
            iflags[#iflags + 1] = "unpowered_inserter"
          end
          if not allowed then
            iflags[#iflags + 1] = "filtered_out"
          end
          if jam then
            iflags[#iflags + 1] = "jammed"
          end
          if not dt or not dt.valid then
            iflags[#iflags + 1] = "dropped_on_ground"
            if #dropped_on_ground_list < 12 then
              dropped_on_ground_list[#dropped_on_ground_list + 1] = {
                inserter_unit_number = ins.unit_number,
                inserter_name = ins.name,
                position = MCP.P(ins.position),
                drop_position = dp and MCP.P(dp) or nil,
                source_producer = prod.unit_number,
              }
            end
          elseif BELT_TYPES[dt.type] then
            local tl = MCP.read_transport_lines(dt)
            if tl and tl.total_items then
              local foreign = {}
              for kname, cnt in pairs(tl.total_items) do
                if kname ~= item and cnt > 0 then foreign[kname] = cnt end
              end
              if next(foreign) and not tl.total_items[item] then
                iflags[#iflags + 1] = "belt_carrying_other_items"
              end
            end
            if allowed and ins_st ~= "no_power" then
              enqueue_belt(dt, 0, 0, "producer:" .. tostring(prod.unit_number))
            end
          elseif CHEST_TYPES[dt.type] then
            if allowed then
              record_chest(dt, 0, "producer:" .. tostring(prod.unit_number))
              -- Follow transfer inserters picking from this direct output chest too!
              local ch_bb = dt.bounding_box
              local ch_ins = surface.find_entities_filtered({
                force = force,
                type = "inserter",
                area = { { ch_bb.left_top.x - 2.6, ch_bb.left_top.y - 2.6 }, { ch_bb.right_bottom.x + 2.6, ch_bb.right_bottom.y + 2.6 } },
              })
              for _, ci in ipairs(ch_ins) do
                if can_see(ci) and ci.pickup_target == dt then
                  local ca = inserter_allows_item(ci, item)
                  local cdt = nil
                  pcall(function() cdt = ci.drop_target end)
                  if ca and cdt and cdt.valid and BELT_TYPES[cdt.type] then
                    enqueue_belt(cdt, 1, 0, "chest_out:" .. tostring(dt.unit_number))
                  end
                end
              end
            end
          else
            local ok_c, role = entity_legitimately_consumes(dt, item)
            if ok_c then
              if allowed then record_consumer(dt, 0, role, "producer:" .. tostring(prod.unit_number)) end
            else
              iflags[#iflags + 1] = "wrong_drop_target"
              if #hijacks < 16 then
                hijacks[#hijacks + 1] = {
                  kind = "producer_wrong_drop_target",
                  inserter_unit_number = ins.unit_number,
                  inserter_name = ins.name,
                  position = MCP.P(ins.position),
                  drop_position = dp and MCP.P(dp) or nil,
                  drop_target = { unit_number = dt.unit_number, name = dt.name, type = dt.type, position = MCP.P(dt.position), role = role },
                  detail = string.format("Output inserter drops '%s' into %s (%s) which does not consume it", item, dt.name, tostring(role)),
                }
              end
            end
          end

          out_ins_list[#out_ins_list + 1] = {
            unit_number = ins.unit_number,
            name = ins.name,
            position = MCP.P(ins.position),
            status = ins_st,
            filters = (#flist > 0) and MCP.arr(flist) or nil,
            filter_mode = (#flist > 0) and fmode or nil,
            drop_position = dp and MCP.P(dp) or nil,
            drop_target = (dt and dt.valid) and { unit_number = dt.unit_number, name = dt.name, type = dt.type, position = MCP.P(dt.position) } or nil,
            jam = jam and { reason = jam.reason, held_item = jam.held_item } or nil,
            flags = (#iflags > 0) and MCP.arr(iflags) or nil,
          }
        end
      end
    end
    if #out_ins_list == 0 then
      p_flags[#p_flags + 1] = "no_output_inserter"
    end
    producers_out[#producers_out + 1] = {
      unit_number = prod.unit_number,
      name = prod.name,
      position = MCP.P(prod.position),
      status = MCP.status_name(prod),
      products_finished = finished,
      output_count = out_count,
      output_inserters = MCP.arr(out_ins_list),
      flags = (#p_flags > 0) and MCP.arr(p_flags) or nil,
    }
  end
end

-- 2. Multi-hop downstream flow BFS across belts, splitters, undergrounds AND picking/diverting inserters
local scanned_belts = 0
local carrying_belts = 0
local truncated = false

while bq_head <= #belt_queue do
  if scanned_belts >= max_steps then
    truncated = true
    break
  end
  local node = belt_queue[bq_head]
  bq_head = bq_head + 1
  local b = node.ent
  if b and b.valid and can_see(b) then
    scanned_belts = scanned_belts + 1
    local tl = MCP.read_transport_lines(b)
    local item_on_belt = (tl and tl.total_items and tl.total_items[item]) or 0
    if item_on_belt > 0 then carrying_belts = carrying_belts + 1 end

    -- Check all inserters picking from this belt tile
    local bp = b.position
    local near_ins = surface.find_entities_filtered({
      force = force,
      type = "inserter",
      area = { { bp.x - 2.6, bp.y - 2.6 }, { bp.x + 2.6, bp.y + 2.6 } },
    })
    local has_picking_inserter = false
    for _, ins in ipairs(near_ins) do
      if can_see(ins) then
        local pt = nil
        pcall(function() pt = ins.pickup_target end)
        if pt == b then
          local allowed, flist, fmode = inserter_allows_item(ins, item)
          if allowed then
            has_picking_inserter = true
            local ik = ekey(ins)
            if not visited_inserters[ik] then
              visited_inserters[ik] = true
              local dt, dp = nil, nil
              pcall(function() dt = ins.drop_target end)
              pcall(function() dp = ins.drop_position end)
              local ins_st = MCP.status_name(ins)
              if not dt or not dt.valid then
                if #hijacks < 16 then
                  hijacks[#hijacks + 1] = {
                    kind = "diverted_to_ground",
                    inserter_unit_number = ins.unit_number,
                    inserter_name = ins.name,
                    position = MCP.P(ins.position),
                    belt_position = MCP.P(bp),
                    drop_position = dp and MCP.P(dp) or nil,
                    unfiltered = (#flist == 0),
                    hop = node.hop,
                    detail = string.format("Inserter at (%.1f, %.1f) picks '%s' off belt and drops onto bare ground", ins.position.x, ins.position.y, item),
                  }
                end
              elseif CHEST_TYPES[dt.type] then
                record_chest(dt, node.hop + 1, "inserter:" .. tostring(ins.unit_number))
                -- Flag unfiltered side-inserter pulling into a chest that already holds other items or if diverted
                if #flist == 0 then
                  local other_items = {}
                  pcall(function()
                    local inv = dt.get_inventory(defines.inventory.chest) or dt.get_inventory(defines.inventory.cargo_wagon)
                    local cnts = MCP.contents(inv) or {}
                    for kname, c in pairs(cnts) do
                      if kname ~= item and c > 0 then other_items[kname] = c end
                    end
                  end)
                  if next(other_items) and #hijacks < 16 then
                    hijacks[#hijacks + 1] = {
                      kind = "unfiltered_diversion_to_mixed_chest",
                      inserter_unit_number = ins.unit_number,
                      inserter_name = ins.name,
                      position = MCP.P(ins.position),
                      belt_position = MCP.P(bp),
                      drop_target = { unit_number = dt.unit_number, name = dt.name, position = MCP.P(dt.position), other_items = other_items, item_count = entity_item_count(dt, item) },
                      hop = node.hop,
                      detail = string.format("Unfiltered inserter at (%.1f, %.1f) diverts '%s' into chest holding other items", ins.position.x, ins.position.y, item),
                    }
                  end
                end
                -- Continue multi-hop if another inserter pulls out of this buffer chest onto a belt
                if node.hop + 1 < max_hops then
                  local cbb = dt.bounding_box
                  local out_ci = surface.find_entities_filtered({
                    force = force,
                    type = "inserter",
                    area = { { cbb.left_top.x - 2.6, cbb.left_top.y - 2.6 }, { cbb.right_bottom.x + 2.6, cbb.right_bottom.y + 2.6 } },
                  })
                  for _, ci in ipairs(out_ci) do
                    if can_see(ci) and ci.pickup_target == dt then
                      local ca = inserter_allows_item(ci, item)
                      local cdt = nil
                      pcall(function() cdt = ci.drop_target end)
                      if ca and cdt and cdt.valid and BELT_TYPES[cdt.type] then
                        enqueue_belt(cdt, node.hop + 1, node.depth + 1, "chest_hop:" .. tostring(dt.unit_number))
                      end
                    end
                  end
                end
              elseif BELT_TYPES[dt.type] then
                -- Belt-to-belt transfer/hijack inserter!
                if #hijacks < 16 then
                  local dt_tl = MCP.read_transport_lines(dt)
                  hijacks[#hijacks + 1] = {
                    kind = "belt_to_belt_diversion",
                    inserter_unit_number = ins.unit_number,
                    inserter_name = ins.name,
                    position = MCP.P(ins.position),
                    status = ins_st,
                    unfiltered = (#flist == 0),
                    filters = (#flist > 0) and MCP.arr(flist) or nil,
                    from_belt = { unit_number = b.unit_number, position = MCP.P(bp) },
                    to_belt = { unit_number = dt.unit_number, name = dt.name, position = MCP.P(dt.position), direction = MCP.dir(dt.direction), items = dt_tl and dt_tl.total_items or nil },
                    hop = node.hop,
                    detail = string.format("Inserter at (%.1f, %.1f) transfers/diverts '%s' from belt (%.1f, %.1f) onto belt (%.1f, %.1f)", ins.position.x, ins.position.y, item, bp.x, bp.y, dt.position.x, dt.position.y),
                  }
                end
                if node.hop + 1 <= max_hops then
                  enqueue_belt(dt, node.hop + 1, node.depth + 1, "divert_inserter:" .. tostring(ins.unit_number))
                end
              else
                local ok_c, role = entity_legitimately_consumes(dt, item)
                if ok_c then
                  record_consumer(dt, node.hop, role, "inserter:" .. tostring(ins.unit_number))
                elseif #hijacks < 16 then
                  hijacks[#hijacks + 1] = {
                    kind = "diverted_to_non_consumer",
                    inserter_unit_number = ins.unit_number,
                    inserter_name = ins.name,
                    position = MCP.P(ins.position),
                    belt_position = MCP.P(bp),
                    unfiltered = (#flist == 0),
                    drop_target = { unit_number = dt.unit_number, name = dt.name, type = dt.type, position = MCP.P(dt.position), role = role },
                    hop = node.hop,
                    detail = string.format("Inserter at (%.1f, %.1f) picks '%s' toward %s (%s) which does not consume it", ins.position.x, ins.position.y, item, dt.name, tostring(role)),
                  }
                end
              end
            end
          end
        end
      end
    end

    -- Collect downstream belt outputs
    local next_ents = {}
    local is_blocked_splitter = false
    if b.type == "splitter" or b.type == "lane-splitter" then
      local sf_name = nil
      local out_prio = nil
      pcall(function()
        local sf = b.splitter_filter
        if sf and sf.name then sf_name = sf.name end
        out_prio = b.splitter_output_priority
      end)
      local outs = {}
      pcall(function()
        local bn = b.belt_neighbours
        if bn and bn.outputs then
          for _, ob in ipairs(bn.outputs) do
            if ob and ob.valid then outs[#outs + 1] = ob end
          end
        end
      end)
      if sf_name and out_prio and out_prio ~= "none" and #outs > 0 then
        -- Determine which output belt is on the filtered side vs unfiltered side using splitter direction
        local dir = b.direction
        local rx, ry = 0, 0
        if dir == defines.direction.north then rx, ry = 1, 0
        elseif dir == defines.direction.east then rx, ry = 0, 1
        elseif dir == defines.direction.south then rx, ry = -1, 0
        elseif dir == defines.direction.west then rx, ry = 0, -1
        end
        for _, ob in ipairs(outs) do
          local dx, dy = ob.position.x - bp.x, ob.position.y - bp.y
          local side_dot = dx * rx + dy * ry
          local ob_side = (side_dot > 0) and "right" or "left"
          local is_filtered_side = (ob_side == out_prio)
          local passes = (sf_name == item) and is_filtered_side or (sf_name ~= item and not is_filtered_side)
          if passes then
            next_ents[#next_ents + 1] = ob
          else
            is_blocked_splitter = true
            if #blocked_splitters < 12 then
              blocked_splitters[#blocked_splitters + 1] = {
                unit_number = b.unit_number,
                name = b.name,
                position = MCP.P(bp),
                splitter_filter = sf_name,
                output_priority = out_prio,
                blocked_branch_position = MCP.P(ob.position),
                reason = (sf_name == item) and "filtered_to_other_side" or "branch_filtered_for_other_item",
              }
            end
          end
        end
      else
        for _, ob in ipairs(outs) do next_ents[#next_ents + 1] = ob end
      end
    else
      pcall(function()
        local bn = b.belt_neighbours
        if bn and bn.outputs then
          for _, ob in ipairs(bn.outputs) do
            if ob and ob.valid then next_ents[#next_ents + 1] = ob end
          end
        end
      end)
    end

    local is_unpaired_ug = false
    if b.type == "underground-belt" then
      pcall(function()
        if b.belt_to_ground_type == "input" then
          local nb = b.underground_belt_neighbour
          if nb and nb.valid then
            next_ents[#next_ents + 1] = nb
          else
            is_unpaired_ug = true
            if #unpaired_ugs < 12 then
              unpaired_ugs[#unpaired_ugs + 1] = {
                unit_number = b.unit_number,
                name = b.name,
                position = MCP.P(bp),
                direction = MCP.dir(b.direction),
                belt_to_ground_type = "input",
              }
            end
          end
        end
      end)
    end

    if #next_ents == 0 then
      if not has_picking_inserter and #terminal_dead_ends < 16 then
        terminal_dead_ends[#terminal_dead_ends + 1] = {
          unit_number = b.unit_number,
          name = b.name,
          position = MCP.P(bp),
          direction = MCP.dir(b.direction),
          item_count = item_on_belt,
          all_items = (tl and tl.total_items and next(tl.total_items)) and tl.total_items or nil,
          unpaired_underground = is_unpaired_ug or nil,
          blocked_splitter = is_blocked_splitter or nil,
          hop = node.hop,
          depth = node.depth,
        }
      end
    else
      for _, ne in ipairs(next_ents) do
        enqueue_belt(ne, node.hop, node.depth + 1, "belt:" .. tostring(b.unit_number))
      end
    end
  end
end

-- 3. Inventory Hotspots: every chest / dead-end / producer where `item` is accumulating
local hotspots = {}
pcall(function()
  local chests = surface.find_entities_filtered({ force = force, type = { "container", "logistic-container", "cargo-wagon" } })
  for _, ch in ipairs(chests) do
    if can_see(ch) then
      local cnt = entity_item_count(ch, item)
      if cnt > 0 then
        hotspots[#hotspots + 1] = {
          kind = "chest",
          unit_number = ch.unit_number,
          name = ch.name,
          position = MCP.P(ch.position),
          count = cnt,
          bar = entity_bar(ch),
          in_flow_graph = visited_chests[ekey(ch)] ~= nil,
        }
      end
    end
  end
end)
for _, td in ipairs(terminal_dead_ends) do
  if (td.item_count or 0) > 0 then
    hotspots[#hotspots + 1] = {
      kind = "belt_dead_end",
      unit_number = td.unit_number,
      name = td.name,
      position = td.position,
      count = td.item_count,
      in_flow_graph = true,
    }
  end
end
for _, p in ipairs(producers_out) do
  if (p.output_count or 0) > 0 then
    hotspots[#hotspots + 1] = {
      kind = "producer_output",
      unit_number = p.unit_number,
      name = p.name,
      position = p.position,
      count = p.output_count,
      status = p.status,
      in_flow_graph = true,
    }
  end
end
table.sort(hotspots, function(a, b) return (a.count or 0) > (b.count or 0) end)
if #hotspots > 20 then
  local trimmed = {}
  for i = 1, 20 do trimmed[i] = hotspots[i] end
  hotspots = trimmed
end

-- 4. Unreached expected consumers (starved machines/labs needing `item`)
local unreached_consumers = {}
for _, ce in ipairs(expected_consumer_ents) do
  if not visited_consumers[ekey(ce)] then
    local st = MCP.status_name(ce)
    if st == "item_ingredient_shortage" or st == "no_ingredients" or st == "missing_science_packs" then
      if #unreached_consumers < 8 then
        local rname = nil
        pcall(function() local r = ce.get_recipe(); if r then rname = r.name end end)
        unreached_consumers[#unreached_consumers + 1] = {
          unit_number = ce.unit_number,
          name = ce.name,
          type = ce.type,
          position = MCP.P(ce.position),
          status = st,
          recipe = rname,
        }
      end
    end
  end
end

-- 5. Breakpoint pinpointing for `target_pos` / `target_unit_number`
local target_diag = nil
local tx, ty = tonumber(args.target_x), tonumber(args.target_y)
if type(args.target_pos) == "table" then
  tx = tonumber(args.target_pos.x or args.target_pos[1])
  ty = tonumber(args.target_pos.y or args.target_pos[2])
elseif type(args.position) == "table" then
  tx = tonumber(args.position.x or args.position[1])
  ty = tonumber(args.position.y or args.position[2])
end
local tun = tonumber(args.target_unit_number or args.unit_number)

if tun ~= nil or (tx ~= nil and ty ~= nil) then
  local target_ent = nil
  if tun ~= nil then
    local all = surface.find_entities_filtered({ force = force })
    for _, e in ipairs(all) do
      if e.valid and e.unit_number == tun and can_see(e) then
        target_ent = e
        break
      end
    end
  elseif tx ~= nil and ty ~= nil then
    if not fair or MCP.is_charted(surface, force, tx, ty) then
      local near = surface.find_entities_filtered({ force = force, position = { tx, ty }, radius = 1.6 })
      local best_d = 1e9
      for _, e in ipairs(near) do
        if can_see(e) and e.type ~= "character" and e.type ~= "entity-ghost" then
          local dx, dy = e.position.x - tx, e.position.y - ty
          local d = dx * dx + dy * dy
          -- Prefer chest/crafting/lab/belt over electric-pole/inserter when clicking center
          local penalty = (e.type == "electric-pole") and 10 or 0
          if d + penalty < best_d then
            best_d = d + penalty
            target_ent = e
          end
        end
      end
    end
  end

  if not target_ent then
    target_diag = {
      reached = false,
      target = (tx and ty) and { position = { x = tx, y = ty } } or { unit_number = tun },
      breakpoint = {
        kind = "target_not_found",
        position = (tx and ty) and { x = tx, y = ty } or nil,
        hint = "No own-force visible entity found at target_pos / target_unit_number.",
      },
    }
  else
    local tk = ekey(target_ent)
    local reached_node = visited_chests[tk] or visited_consumers[tk] or visited_belts[tk]
    local cur_cnt = entity_item_count(target_ent, item)
    if reached_node then
      target_diag = {
        reached = true,
        target = { unit_number = target_ent.unit_number, name = target_ent.name, type = target_ent.type, position = MCP.P(target_ent.position) },
        current_count = cur_cnt,
        hop_count = reached_node.hop or 0,
        via = reached_node.via,
        upstream_hijacks_present = (#hijacks > 0) or nil,
      }
    else
      -- Reverse trace from target to pinpoint the EXACT first broken hop!
      local bp = nil
      local rev_chain = {}

      local function dir_delta(d)
        if d == defines.direction.north then return 0, -1
        elseif d == defines.direction.east then return 1, 0
        elseif d == defines.direction.south then return 0, 1
        elseif d == defines.direction.west then return -1, 0
        end
        return 0, 0
      end

      -- Walk upstream from a belt to find where the belt feeding target starts / breaks
      local function trace_reverse_belt(start_b)
        local seen_r = {}
        local q = { start_b }
        local qh = 1
        local steps = 0
        local source_heads = {}
        while qh <= #q and steps < 96 do
          local cb = q[qh]; qh = qh + 1
          local ck = ekey(cb)
          if not seen_r[ck] and cb.valid and can_see(cb) then
            seen_r[ck] = true
            steps = steps + 1
            local ins_in = {}
            pcall(function()
              local bn = cb.belt_neighbours
              if bn and bn.inputs then
                for _, ib in ipairs(bn.inputs) do
                  if ib and ib.valid then ins_in[#ins_in + 1] = ib end
                end
              end
            end)
            if cb.type == "underground-belt" and cb.belt_to_ground_type == "output" then
              local nb = nil
              pcall(function() nb = cb.underground_belt_neighbour end)
              if nb and nb.valid then
                ins_in[#ins_in + 1] = nb
              else
                return {
                  kind = "unconnected_underground",
                  position = MCP.P(cb.position),
                  entity = { unit_number = cb.unit_number, name = cb.name, direction = MCP.dir(cb.direction) },
                  detail = string.format("Underground belt output at (%.1f, %.1f) has no paired input!", cb.position.x, cb.position.y),
                  hint = "Place matching underground-belt input facing " .. tostring(MCP.dir(cb.direction)) .. " within underground reach.",
                }
              end
            end
            if cb.type == "splitter" or cb.type == "lane-splitter" then
              local sf = nil
              pcall(function() sf = cb.splitter_filter end)
              if sf and sf.name and sf.name ~= item then
                -- Check if upstream of this splitter IS in the producer flow graph!
                for _, ib in ipairs(ins_in) do
                  if visited_belts[ekey(ib)] then
                    return {
                      kind = "blocked_splitter_filter",
                      position = MCP.P(cb.position),
                      entity = { unit_number = cb.unit_number, name = cb.name, splitter_filter = sf.name, output_priority = cb.splitter_output_priority },
                      detail = string.format("Splitter at (%.1f, %.1f) filters '%s' and blocks '%s' from reaching target!", cb.position.x, cb.position.y, sf.name, item),
                      hint = "Update splitter_filter / output_priority via ai_configure(unit_number=" .. tostring(cb.unit_number) .. ").",
                    }
                  end
                end
              end
            end
            if #ins_in == 0 then
              source_heads[#source_heads + 1] = cb
            else
              for _, ib in ipairs(ins_in) do q[#q + 1] = ib end
            end
          end
        end

        -- Inspect each upstream head of target's belt for reversed belt, 1-tile gap, or missing handoff
        for _, hb in ipairs(source_heads) do
          local dx, dy = dir_delta(hb.direction)
          -- Tile immediately behind the head belt (where input should come from)
          local bx, by = hb.position.x - dx, hb.position.y - dy
          local behind = surface.find_entities_filtered({ force = force, position = { bx, by }, radius = 0.45 })
          for _, be in ipairs(behind) do
            if can_see(be) and BELT_TYPES[be.type] then
              if be.direction ~= hb.direction then
                return {
                  kind = "reversed_belt",
                  position = MCP.P(be.position),
                  entity = { unit_number = be.unit_number, name = be.name, direction = MCP.dir(be.direction), expected_direction = MCP.dir(hb.direction) },
                  detail = string.format("Belt at (%.1f, %.1f) faces %s instead of feeding into (%.1f, %.1f) (%s)!", be.position.x, be.position.y, tostring(MCP.dir(be.direction)), hb.position.x, hb.position.y, tostring(MCP.dir(hb.direction))),
                  hint = "Rotate belt with ai_rotate(unit_number=" .. tostring(be.unit_number) .. ", direction='" .. tostring(MCP.dir(hb.direction)) .. "').",
                }
              end
            end
          end
          -- Check 1-tile gap: is there a visited flow belt 2 tiles behind (leaving 1 empty tile at bx, by)?
          local b2x, b2y = hb.position.x - dx * 2, hb.position.y - dy * 2
          local behind2 = surface.find_entities_filtered({ force = force, position = { b2x, b2y }, radius = 0.45 })
          for _, b2 in ipairs(behind2) do
            if can_see(b2) and BELT_TYPES[b2.type] and visited_belts[ekey(b2)] then
              return {
                kind = "gap_pos",
                position = { x = MCP.round(bx, 1), y = MCP.round(by, 1) },
                upstream_belt = { unit_number = b2.unit_number, position = MCP.P(b2.position) },
                downstream_belt = { unit_number = hb.unit_number, position = MCP.P(hb.position) },
                detail = string.format("1-tile belt gap at (%.1f, %.1f) separating producer flow belt (%.1f, %.1f) from target belt (%.1f, %.1f)!", bx, by, b2.position.x, b2.position.y, hb.position.x, hb.position.y),
                hint = string.format("Place a %s at (%.1f, %.1f) facing %s.", hb.name, bx, by, tostring(MCP.dir(hb.direction))),
              }
            end
          end
          rev_chain[#rev_chain + 1] = { unit_number = hb.unit_number, name = hb.name, position = MCP.P(hb.position), direction = MCP.dir(hb.direction) }
        end
        return nil
      end

      if #producer_ents == 0 then
        bp = {
          kind = "no_producers_built",
          detail = string.format("No machines on %s are currently producing '%s'.", surface.name, item),
          hint = "Build an assembling-machine/furnace/drill producing '" .. item .. "'.",
        }
      else
        -- Check target's own input inserters first if target is chest/machine/lab
        if BELT_TYPES[target_ent.type] then
          bp = trace_reverse_belt(target_ent)
        else
          local tbb = target_ent.bounding_box
          local t_ins = surface.find_entities_filtered({
            force = force,
            type = "inserter",
            area = { { tbb.left_top.x - 2.6, tbb.left_top.y - 2.6 }, { tbb.right_bottom.x + 2.6, tbb.right_bottom.y + 2.6 } },
          })
          local feeding_ins = {}
          for _, ins in ipairs(t_ins) do
            if can_see(ins) then
              local dt = nil
              pcall(function() dt = ins.drop_target end)
              if dt == target_ent then feeding_ins[#feeding_ins + 1] = ins end
            end
          end
          if #feeding_ins == 0 then
            bp = {
              kind = "missing_input_inserter",
              position = MCP.P(target_ent.position),
              entity = { unit_number = target_ent.unit_number, name = target_ent.name },
              detail = string.format("Target %s at (%.1f, %.1f) has NO inserter dropping into it!", target_ent.name, target_ent.position.x, target_ent.position.y),
              hint = "Place an inserter dropping into target from the supplying belt/producer.",
            }
          else
            for _, ins in ipairs(feeding_ins) do
              local allowed, flist = inserter_allows_item(ins, item)
              local ins_st = MCP.status_name(ins)
              local pt = nil
              pcall(function() pt = ins.pickup_target end)
              if not allowed then
                bp = {
                  kind = "filter_mismatch",
                  position = MCP.P(ins.position),
                  entity = { unit_number = ins.unit_number, name = ins.name, filters = MCP.arr(flist) },
                  detail = string.format("Input inserter at (%.1f, %.1f) filters out '%s'!", ins.position.x, ins.position.y, item),
                  hint = "Update inserter filters via ai_configure(unit_number=" .. tostring(ins.unit_number) .. ").",
                }
                break
              elseif ins_st == "no_power" or ins_st == "no_fuel" then
                bp = {
                  kind = "unpowered_inserter",
                  position = MCP.P(ins.position),
                  entity = { unit_number = ins.unit_number, name = ins.name, status = ins_st },
                  detail = string.format("Input inserter at (%.1f, %.1f) has status '%s'!", ins.position.x, ins.position.y, tostring(ins_st)),
                  hint = "Power or refuel the input inserter.",
                }
                break
              elseif pt and pt.valid and BELT_TYPES[pt.type] then
                bp = trace_reverse_belt(pt)
                if bp then break end
              end
            end
          end
        end

        -- If reverse trace didn't hit a local gap/filter/underground, inspect producer-side defects!
        if not bp then
          if #dropped_on_ground_list > 0 then
            local dg = dropped_on_ground_list[1]
            bp = {
              kind = "dropped_on_ground",
              position = dg.drop_position or dg.position,
              entity = { unit_number = dg.inserter_unit_number, name = dg.inserter_name },
              detail = string.format("Producer output inserter at (%.1f, %.1f) drops '%s' onto bare ground!", dg.position.x, dg.position.y, item),
              hint = "Place a belt or chest at drop_position or rotate the output inserter.",
            }
          elseif #hijacks > 0 then
            local hj = hijacks[1]
            bp = {
              kind = "diverted_by_inserter_at",
              position = hj.position,
              entity = { unit_number = hj.inserter_unit_number, name = hj.inserter_name },
              detail = hj.detail,
              hint = "Remove, rotate, or filter the diverting inserter at (" .. tostring(hj.position.x) .. ", " .. tostring(hj.position.y) .. ").",
            }
          elseif #blocked_splitters > 0 then
            local bs = blocked_splitters[1]
            bp = {
              kind = "blocked_splitter_filter",
              position = bs.position,
              entity = { unit_number = bs.unit_number, name = bs.name, splitter_filter = bs.splitter_filter },
              detail = string.format("Splitter at (%.1f, %.1f) blocks '%s' via filter '%s'.", bs.position.x, bs.position.y, item, tostring(bs.splitter_filter)),
              hint = "Check splitter_filter / output_priority via ai_configure.",
            }
          elseif #unpaired_ugs > 0 then
            local ug = unpaired_ugs[1]
            bp = {
              kind = "unconnected_underground",
              position = ug.position,
              entity = { unit_number = ug.unit_number, name = ug.name, direction = ug.direction },
              detail = string.format("Underground belt input at (%.1f, %.1f) has no paired exit!", ug.position.x, ug.position.y),
              hint = "Place the matching underground-belt output.",
            }
          else
            -- Check if any producer has no_output_inserter or unpowered_inserter
            for _, p in ipairs(producers_out) do
              if p.flags then
                for _, fl in ipairs(p.flags) do
                  if fl == "no_output_inserter" then
                    bp = {
                      kind = "missing_output_inserter",
                      position = p.position,
                      entity = { unit_number = p.unit_number, name = p.name },
                      detail = string.format("Producer %s at (%.1f, %.1f) has NO output inserter!", p.name, p.position.x, p.position.y),
                      hint = "Place an output inserter pulling from this producer onto the belt/chest.",
                    }
                    break
                  end
                end
              end
              if bp then break end
            end
          end
        end

        -- Fallback: report closest terminal belt / producer head to target
        if not bp then
          local closest_term = nil
          local best_d2 = 1e12
          for _, td in ipairs(terminal_dead_ends) do
            local dx, dy = td.position.x - target_ent.position.x, td.position.y - target_ent.position.y
            local d2 = dx * dx + dy * dy
            if d2 < best_d2 then best_d2 = d2; closest_term = td end
          end
          bp = {
            kind = "disconnected_flow",
            position = closest_term and closest_term.position or (rev_chain[1] and rev_chain[1].position) or MCP.P(target_ent.position),
            closest_flow_dead_end = closest_term,
            target_upstream_heads = (#rev_chain > 0) and MCP.arr(rev_chain) or nil,
            detail = string.format("Producer flow graph for '%s' never connects to target %s at (%.1f, %.1f).", item, target_ent.name, target_ent.position.x, target_ent.position.y),
            hint = "Connect closest_flow_dead_end to target_upstream_heads (or inspect inventory_hotspots & hijacks_and_diversions).",
          }
        end
      end

      target_diag = {
        reached = false,
        target = { unit_number = target_ent.unit_number, name = target_ent.name, type = target_ent.type, position = MCP.P(target_ent.position) },
        current_count = cur_cnt,
        breakpoint = bp,
      }
    end
  end
end

-- Serialize reachable lists cleanly
local chests_out = {}
for _, v in pairs(visited_chests) do chests_out[#chests_out + 1] = v end
table.sort(chests_out, function(a, b) return (a.count or 0) > (b.count or 0) end)

local consumers_out = {}
for _, v in pairs(visited_consumers) do consumers_out[#consumers_out + 1] = v end

local flow_defects = nil
if #unpaired_ugs > 0 or #blocked_splitters > 0 or #terminal_dead_ends > 0 or #dropped_on_ground_list > 0 then
  flow_defects = {
    unpaired_undergrounds = (#unpaired_ugs > 0) and MCP.arr(unpaired_ugs) or nil,
    blocked_splitters = (#blocked_splitters > 0) and MCP.arr(blocked_splitters) or nil,
    terminal_dead_ends = (#terminal_dead_ends > 0) and MCP.arr(terminal_dead_ends) or nil,
    dropped_on_ground = (#dropped_on_ground_list > 0) and MCP.arr(dropped_on_ground_list) or nil,
  }
end

return {
  ok = true,
  surface = surface.name,
  item = item,
  produced_per_min = prod_1m,
  consumed_per_min = cons_1m,
  flow_summary = {
    producers = #producers_out,
    visited_belts = scanned_belts,
    carrying_belts = carrying_belts,
    reachable_chests = #chests_out,
    reachable_consumers = #consumers_out,
    hijacks_and_diversions = #hijacks,
    terminal_dead_ends = #terminal_dead_ends,
    unpaired_undergrounds = #unpaired_ugs,
    blocked_splitters = #blocked_splitters,
    dropped_on_ground = #dropped_on_ground_list,
    truncated = truncated or nil,
  },
  producers = MCP.arr(producers_out),
  reachable_chests = (#chests_out > 0) and MCP.arr(chests_out) or MCP.arr({}),
  reachable_consumers = (#consumers_out > 0) and MCP.arr(consumers_out) or MCP.arr({}),
  hijacks_and_diversions = (#hijacks > 0) and MCP.arr(hijacks) or nil,
  flow_defects = flow_defects,
  inventory_hotspots = (#hotspots > 0) and MCP.arr(hotspots) or MCP.arr({}),
  unreached_expected_consumers = (#unreached_consumers > 0) and MCP.arr(unreached_consumers) or nil,
  target_diagnosis = target_diag,
}
