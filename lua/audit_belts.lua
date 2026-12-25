-- audit_belts: 1-tick graph-level belt topology & lane-homogeneity audit (read-only, strictly fair-play).
-- Detects 5 lethal belt defects across charted own-force belts:
--   1) head_on_belts: two adjacent belts pointing directly into each other
--   2) unpaired_underground_belts: orphan underground-belt inputs/outputs with no neighbour
--   3) contaminated_lanes: any single lane (left/right) carrying >= 2 distinct item types
--   4) obstacle_gaps: belt aimed straight into a rock/tree OR a 1-tile empty gap before a same-direction belt
--   5) dead_end_loaded_belts: loaded belt terminating with no downstream belt/inserter/loader
local surface = MCP.surface(args)
local force = MCP.force(args)
local fair = args._fair_play == true
local only_mixed = args.only_mixed_lanes == true
local max_results = args.max_results and math.max(1, math.min(200, math.floor(tonumber(args.max_results) or 50))) or nil
local sample_limit = max_results or math.max(1, math.min(200, math.floor(tonumber(args.sample_limit) or 16)))

local area = MCP.area(args)
local flt = { force = force, type = { "transport-belt", "underground-belt", "splitter" } }
if area then flt.area = area end

local raw = surface.find_entities_filtered(flt)
local belts = {}
local by_tile = {}
local function tkey(tx, ty) return tx * 100000 + ty end

local MAX_SCAN = 12000
local charted_chunks = {}
local function can_see_own(e)
  if not fair then return true end
  local ep = e.position
  local cx, cy = math.floor(ep.x / 32), math.floor(ep.y / 32)
  local ck = cx * 100000 + cy
  local v = charted_chunks[ck]
  if v == nil then
    v = MCP.is_charted(surface, force, ep.x, ep.y) == true
    charted_chunks[ck] = v
  end
  return v
end
local function add_belt(e)
  if #belts >= MAX_SCAN then return end
  if e.valid and can_see_own(e) then
    belts[#belts + 1] = e
    if not only_mixed or e.type == "transport-belt" then
      local bb = e.bounding_box
      local x0, y0 = math.floor(bb.left_top.x + 0.05), math.floor(bb.left_top.y + 0.05)
      local x1, y1 = math.ceil(bb.right_bottom.x - 0.05) - 1, math.ceil(bb.right_bottom.y - 0.05) - 1
      if x1 < x0 then x1 = x0 end
      if y1 < y0 then y1 = y0 end
      for ty = y0, y1 do
        for tx = x0, x1 do
          by_tile[tkey(tx, ty)] = e
        end
      end
    end
  end
end

if #raw > MAX_SCAN then
  -- Prioritize underground-belts and splitters first so topology-critical pairs are never truncated!
  for i = 1, #raw do
    local e = raw[i]
    if e.valid and (e.type == "underground-belt" or e.type == "splitter") then
      add_belt(e)
    end
  end
  for i = 1, #raw do
    if #belts >= MAX_SCAN then break end
    local e = raw[i]
    if e.valid and e.type == "transport-belt" then
      add_belt(e)
    end
  end
else
  for i = 1, #raw do
    add_belt(raw[i])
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

local head_on = {}
local seen_ho = {}
local unpaired_ug = {}
local contaminated = {}
local obstacle_gaps = {}
local dead_ends = {}
local consumer_mismatches = {}

local head_on_total = 0
local unpaired_total = 0
local contaminated_total = 0
local gaps_total = 0
local dead_end_total = 0
local consumer_mismatch_total = 0
local starved_shared_lanes_filtered = 0

-- Pre-index own-force inserters by pickup tile so dead-end & universal consumer-belt mismatch checks are O(1)!
-- Skipped completely in `only_mixed_lanes=true` fast path to minimize single-tick Lua cost in large saves.
local pickup_tiles = {}
local tile_consumers = {}
local STARVED_ST = {
  [defines.entity_status.item_ingredient_shortage] = true,
  [defines.entity_status.no_ingredients] = true,
  [defines.entity_status.missing_science_packs] = true,
  [defines.entity_status.no_fuel] = true,
}
if not only_mixed then
pcall(function()
  local iflt = { force = force, type = "inserter" }
  if area then iflt.area = { { area[1][1] - 3, area[1][2] - 3 }, { area[2][1] + 3, area[2][2] + 3 } } end
  local ins_list = surface.find_entities_filtered(iflt)
  for i = 1, #ins_list do
    local ins = ins_list[i]
    if ins.valid then
      local pp = ins.pickup_position
      if pp then
        local pk = tkey(math.floor(pp.x), math.floor(pp.y))
        pickup_tiles[pk] = true
        local dt = ins.drop_target
        if dt and dt.valid and dt.force == force then
          local dty = dt.type
          if dty == "lab" or dty == "assembling-machine" or dty == "rocket-silo" or dty == "furnace" or dty == "boiler" or dty == "reactor" then
            local rec_info = tile_consumers[pk]
            if not rec_info then
              rec_info = { accepted = {}, accepts_fuel = false, any_starved = false, all_labs = true, sample = nil }
              tile_consumers[pk] = rec_info
            end
            if dty ~= "lab" then rec_info.all_labs = false end
            local is_st = (dt.status ~= nil and STARVED_ST[dt.status] == true)
            if is_st then
              rec_info.any_starved = true
              if not rec_info.sample then
                rec_info.sample = { name = dt.name, type = dty, unit_number = dt.unit_number, status = MCP.status_name(dt) }
              end
            elseif not rec_info.sample then
              rec_info.sample = { name = dt.name, type = dty, unit_number = dt.unit_number, status = MCP.status_name(dt) }
            end
            if dt.burner then rec_info.accepts_fuel = true end
            if dty == "lab" then
              pcall(function()
                for _, nm in pairs(dt.prototype.lab_inputs or {}) do rec_info.accepted[nm] = true end
              end)
            elseif dty == "assembling-machine" or dty == "rocket-silo" or dty == "furnace" then
              pcall(function()
                local r = dt.get_recipe()
                if not r and dty == "furnace" then r = dt.previous_recipe end
                if r and r.ingredients then
                  for _, ing in pairs(r.ingredients) do
                    if (ing.type or "item") == "item" and ing.name then rec_info.accepted[ing.name] = true end
                  end
                end
              end)
            end
          end
        end
      end
    end
  end
end)
end

local early_stopped = false
local scanned_count = 0

local function tc_accepts(tc_entry, iname)
  if not tc_entry then return false end
  if tc_entry.accepted[iname] == true then return true end
  if tc_entry.accepts_fuel then
    local ip = prototypes.item[iname]
    if ip and (ip.fuel_value or 0) > 0 then return true end
  end
  return false
end

-- Check whether a starved consumer's 2-lane belt (1 empty lane + 1 occupied lane) is simply a
-- clean shared/dual-lane belt with an `empty_supply_lane` rather than foreign contamination:
-- returns true if EITHER (a) every item in `foreign_map` is legitimately accepted by another
-- consumer on the same belt run (64-hop downstream + upstream BFS, traversing undergrounds and
-- splitters), OR (b) any tile upstream/downstream on the same belt run carries an item accepted
-- by `self_tc` (proving the empty partner lane genuinely supplies this consumer and simply ran dry).
local function belt_run_accepts_foreign(start_e, foreign_map, self_tc)
  local remaining = {}
  local rem_count = 0
  for iname, _ in pairs(foreign_map) do
    remaining[iname] = true
    rem_count = rem_count + 1
  end
  if rem_count == 0 then return true end

  local function mark_tile(mx, my)
    local tc_e = tile_consumers[tkey(mx, my)]
    if not tc_e then return false end
    for iname, _ in pairs(remaining) do
      if tc_accepts(tc_e, iname) then
        remaining[iname] = nil
        rem_count = rem_count - 1
      end
    end
    return rem_count == 0
  end

  local function belt_carries_accepted(be)
    if not self_tc or not be or not be.valid then return false end
    local found = false
    local ml = (be.type == "splitter") and 4 or 2
    for li = 1, ml do
      pcall(function()
        local line = be.get_transport_line(li)
        if line and line.valid and #line > 0 then
          local lm = MCP.contents(line)
          if lm then
            for iname, cnt in pairs(lm) do
              if cnt > 0 and tc_accepts(self_tc, iname) then
                found = true
                return
              end
            end
          end
        end
      end)
      if found then return true end
    end
    return false
  end

  local visited = {}
  local q = { start_e }
  local qh = 1
  visited[start_e.unit_number or tkey(math.floor(start_e.position.x), math.floor(start_e.position.y))] = true
  while qh <= #q and qh <= 64 do
    local cur = q[qh]; qh = qh + 1
    if cur and cur.valid then
      local cx, cy = math.floor(cur.position.x), math.floor(cur.position.y)
      if cur ~= start_e and (mark_tile(cx, cy) or belt_carries_accepted(cur)) then return true end
      local cdx, cdy = dir_delta(cur.direction)
      local nexts = {}
      if cur.type == "underground-belt" then
        local btg, nb = nil, nil
        pcall(function() btg = cur.belt_to_ground_type; nb = cur.underground_belt_neighbour end)
        if btg == "input" and nb and nb.valid then
          nexts[#nexts + 1] = nb
        elseif btg == "output" and (cdx ~= 0 or cdy ~= 0) then
          local nxt = by_tile[tkey(cx + cdx, cy + cdy)]
          if nxt and nxt.valid then nexts[#nexts + 1] = nxt end
        end
      elseif cur.type == "transport-belt" and (cdx ~= 0 or cdy ~= 0) then
        local nxt = by_tile[tkey(cx + cdx, cy + cdy)]
        if nxt and nxt.valid and nxt.direction ~= opp_dir(cur.direction) then
          nexts[#nexts + 1] = nxt
        end
      elseif cur.type == "splitter" and (cdx ~= 0 or cdy ~= 0) then
        local bb = cur.bounding_box
        local x0, y0 = math.floor(bb.left_top.x + 0.05), math.floor(bb.left_top.y + 0.05)
        local x1, y1 = math.ceil(bb.right_bottom.x - 0.05) - 1, math.ceil(bb.right_bottom.y - 0.05) - 1
        for sty = y0, y1 do
          for stx = x0, x1 do
            local nxt = by_tile[tkey(stx + cdx, sty + cdy)]
            if nxt and nxt.valid and nxt ~= cur and nxt.direction ~= opp_dir(cur.direction) then
              nexts[#nexts + 1] = nxt
            end
          end
        end
      end
      for _, nx in ipairs(nexts) do
        local nk = nx.unit_number or tkey(math.floor(nx.position.x), math.floor(nx.position.y))
        if not visited[nk] then
          visited[nk] = true
          q[#q + 1] = nx
        end
      end
    end
  end

  local uvis = {}
  local uq = { start_e }
  local uqh = 1
  uvis[start_e.unit_number or tkey(math.floor(start_e.position.x), math.floor(start_e.position.y))] = true
  local CARD = { { 1, 0 }, { -1, 0 }, { 0, 1 }, { 0, -1 } }
  while uqh <= #uq and uqh <= 64 do
    local cur = uq[uqh]; uqh = uqh + 1
    if cur and cur.valid then
      local cx, cy = math.floor(cur.position.x), math.floor(cur.position.y)
      if cur ~= start_e and (mark_tile(cx, cy) or belt_carries_accepted(cur)) then return true end
      local prevs = {}
      if cur.type == "underground-belt" then
        local btg, nb = nil, nil
        pcall(function() btg = cur.belt_to_ground_type; nb = cur.underground_belt_neighbour end)
        if btg == "output" and nb and nb.valid then
          prevs[#prevs + 1] = nb
        end
      end
      if cur.type == "splitter" then
        local bb = cur.bounding_box
        local x0, y0 = math.floor(bb.left_top.x + 0.05), math.floor(bb.left_top.y + 0.05)
        local x1, y1 = math.ceil(bb.right_bottom.x - 0.05) - 1, math.ceil(bb.right_bottom.y - 0.05) - 1
        local sdx, sdy = dir_delta(cur.direction)
        for sty = y0, y1 do
          for stx = x0, x1 do
            local pe = by_tile[tkey(stx - sdx, sty - sdy)]
            if pe and pe.valid and pe ~= cur and pe.direction == cur.direction then
              prevs[#prevs + 1] = pe
            end
          end
        end
      else
        for _, d in ipairs(CARD) do
          local px, py = cx + d[1], cy + d[2]
          local pe = by_tile[tkey(px, py)]
          if pe and pe.valid and pe ~= cur then
            local pdx, pdy = dir_delta(pe.direction)
            if px + pdx == cx and py + pdy == cy then
              local ok_in = (pe.type == "transport-belt" or pe.type == "splitter")
              if not ok_in and pe.type == "underground-belt" then
                local pbtg = nil
                pcall(function() pbtg = pe.belt_to_ground_type end)
                ok_in = (pbtg == "output")
              end
              if ok_in then prevs[#prevs + 1] = pe end
            end
          end
        end
      end
      for _, pr in ipairs(prevs) do
        local pk = pr.unit_number or tkey(math.floor(pr.position.x), math.floor(pr.position.y))
        if not uvis[pk] then
          uvis[pk] = true
          uq[#uq + 1] = pr
        end
      end
    end
  end

  return rem_count == 0
end
for i = 1, #belts do
  if only_mixed and #contaminated >= sample_limit then
    early_stopped = true
    break
  end
  scanned_count = scanned_count + 1
  local e = belts[i]
  local pos = MCP.P(e.position)
  local tx, ty = math.floor(e.position.x), math.floor(e.position.y)
  local dx, dy = dir_delta(e.direction)

  -- 1) Check lane homogeneity & item totals on transport lines 1 (left) and 2 (right)
  --    Fast closure-free O(1) `#line > 0` skip avoids allocating closures/tables for empty belt lines!
  local total_items = 0
  local all_items = {}
  local lane_items = {}
  local max_lines = (e.type == "splitter") and 4 or 2
  for li = 1, max_lines do
    local line = e.get_transport_line(li)
    if line and line.valid and #line > 0 then
      local raw_c = line.get_contents()
      local lmap = {}
      local distinct = 0
      for idx = 1, #raw_c do
        local entry = raw_c[idx]
        local iname = entry.name
        local cnt = entry.count or 0
        if iname and cnt > 0 then
          if not lmap[iname] then distinct = distinct + 1 end
          lmap[iname] = (lmap[iname] or 0) + cnt
          all_items[iname] = (all_items[iname] or 0) + cnt
          total_items = total_items + cnt
        end
      end
      if distinct > 0 then
        lane_items[li] = lmap
        if distinct >= 2 then
          contaminated_total = contaminated_total + 1
          if #contaminated < sample_limit then
            contaminated[#contaminated + 1] = {
              unit_number = e.unit_number,
              name = e.name,
              x = pos.x,
              y = pos.y,
              position = pos,
              flush_pos = pos,
              direction = MCP.dir(e.direction),
              lane = (li % 2 == 1) and "left" or "right",
              line_index = li,
              items = lmap,
            }
          end
        end
      end
    end
  end
  -- Cross-tile same-lane check: catch mixed items spaced >0.5 tiles apart on two consecutive same-direction belts!
  if total_items > 0 and e.type == "transport-belt" and (dx ~= 0 or dy ~= 0) then
    local front = by_tile[tkey(tx + dx, ty + dy)]
    if front and front.valid and front.type == "transport-belt" and front.direction == e.direction then
      for li = 1, 2 do
        local cur_m = lane_items[li]
        if cur_m then
          local fl = front.get_transport_line(li)
          if fl and fl.valid and #fl > 0 then
            local fraw = fl.get_contents()
            if #fraw > 0 then
              local diff_found = false
              for idx = 1, #fraw do
                local fn = fraw[idx].name
                if fn and (fraw[idx].count or 0) > 0 and not cur_m[fn] then
                  diff_found = true
                  break
                end
              end
              if diff_found then
                local combined = {}
                for k, v in pairs(cur_m) do combined[k] = v end
                for idx = 1, #fraw do
                  local fn = fraw[idx].name
                  local fc = fraw[idx].count or 0
                  if fn and fc > 0 then combined[fn] = (combined[fn] or 0) + fc end
                end
                contaminated_total = contaminated_total + 1
                if #contaminated < sample_limit then
                  contaminated[#contaminated + 1] = {
                    unit_number = e.unit_number,
                    name = e.name,
                    x = pos.x,
                    y = pos.y,
                    position = pos,
                    flush_pos = pos,
                    direction = MCP.dir(e.direction),
                    lane = (li == 1) and "left" or "right",
                    line_index = li,
                    cross_tile = true,
                    items = combined,
                  }
                end
              end
            end
          end
        end
      end
    end
  end

  if only_mixed then goto continue_belt end

  -- 1b) Universal consumer-belt mismatch: starved consumer picking from a belt carrying foreign items
  --     (zero false positives on shared 2-lane belts: triggers ONLY when consumer is starved AND either
  --     zero items on the belt are accepted by any consumer on this tile, or a starved lab's feeder belt
  --     carries non-lab items — AND skips starved shared 2-lane belts where the consumer's partner lane
  --     is simply empty while the occupied lane legitimately feeds another consumer on the same belt run!)
  if total_items > 0 then
    local tc = tile_consumers[tkey(tx, ty)]
    if tc and tc.any_starved and (next(tc.accepted) ~= nil or tc.accepts_fuel) then
      local foreign = {}
      local accepted_present = false
      for iname, cnt in pairs(all_items) do
        if tc_accepts(tc, iname) then
          accepted_present = true
        else
          foreign[iname] = cnt
        end
      end
      if next(foreign) and ((not accepted_present) or tc.all_labs) then
        local is_starved_shared_lane = false
        if (not tc.all_labs) and (e.type == "transport-belt" or e.type == "underground-belt") then
          local l1_has = (lane_items[1] ~= nil and next(lane_items[1]) ~= nil)
          local l2_has = (lane_items[2] ~= nil and next(lane_items[2]) ~= nil)
          if (l1_has ~= l2_has) and belt_run_accepts_foreign(e, foreign, tc) then
            is_starved_shared_lane = true
            starved_shared_lanes_filtered = starved_shared_lanes_filtered + 1
          end
        end
        if not is_starved_shared_lane then
          consumer_mismatch_total = consumer_mismatch_total + 1
          if #consumer_mismatches < sample_limit then
            consumer_mismatches[#consumer_mismatches + 1] = {
              unit_number = e.unit_number,
              name = e.name,
              position = MCP.P(e.position),
              direction = MCP.dir(e.direction),
              foreign_items = foreign,
              all_items = all_items,
              consumer = tc.sample,
            }
          end
        end
      end
    end
  end

  -- 2) Unpaired underground belts
  local is_ug_in_paired = false
  if e.type == "underground-belt" then
    local nb = nil
    local btg = nil
    pcall(function()
      nb = e.underground_belt_neighbour
      btg = e.belt_to_ground_type
    end)
    if nb and nb.valid then
      if btg == "input" then is_ug_in_paired = true end
    else
      unpaired_total = unpaired_total + 1
      if #unpaired_ug < sample_limit then
        unpaired_ug[#unpaired_ug + 1] = {
          unit_number = e.unit_number,
          name = e.name,
          position = MCP.P(e.position),
          direction = MCP.dir(e.direction),
          belt_to_ground_type = btg or "input",
          expected_pair_type = (btg == "output") and "input" or "output",
          has_items = total_items > 0,
          items = (total_items > 0) and all_items or nil,
        }
      end
    end
  end

  -- 3) Head-on collisions, obstacle/1-tile gaps, and loaded dead-ends (for 1x1 belts & underground outputs)
  if (e.type == "transport-belt" or (e.type == "underground-belt" and not is_ug_in_paired)) and (dx ~= 0 or dy ~= 0) then
    local is_ug_in = (e.type == "underground-belt")
    local btg = nil
    if is_ug_in then pcall(function() btg = e.belt_to_ground_type end) end
    if btg ~= "input" then
      local fx, fy = tx + dx, ty + dy
      local front = by_tile[tkey(fx, fy)]
      if front and front.valid then
        -- Head-on collision: front 1x1 transport-belt points directly back into us!
        if front.type == "transport-belt" and front.direction == opp_dir(e.direction) then
          local u1, u2 = e.unit_number or 0, front.unit_number or 0
          local pk = (u1 < u2) and (tostring(u1) .. ":" .. tostring(u2)) or (tostring(u2) .. ":" .. tostring(u1))
          if not seen_ho[pk] then
            seen_ho[pk] = true
            head_on_total = head_on_total + 1
            if #head_on < sample_limit then
              head_on[#head_on + 1] = {
                a = { unit_number = e.unit_number, position = MCP.P(e.position), direction = MCP.dir(e.direction) },
                b = { unit_number = front.unit_number, position = MCP.P(front.position), direction = MCP.dir(front.direction) },
              }
            end
          end
        end
      else
        -- Front tile has no belt: check if blocked by rock/tree, or 1-tile gap before a same-direction belt, or loaded dead-end!
        local two_ahead = by_tile[tkey(tx + dx * 2, ty + dy * 2)]
        local is_aligned_next = two_ahead and two_ahead.valid and two_ahead.direction == e.direction
          and (two_ahead.type == "transport-belt" or two_ahead.type == "underground-belt")
        local f_flt = { area = { { fx + 0.1, fy + 0.1 }, { fx + 0.9, fy + 0.9 } } }
        if total_items == 0 and not is_aligned_next then
          -- Fast typed query when an empty belt cannot be a 1-tile gap or loaded dead-end
          f_flt.type = { "tree", "simple-entity" }
          f_flt.limit = 1
        end
        local front_ents = surface.find_entities_filtered(f_flt)
        local has_loader = false
        local obs = nil
        local has_other_building = false
        for _, fe in ipairs(front_ents) do
          if fe.valid then
            if fe.type == "loader" or fe.type == "loader-1x1" then
              has_loader = true
            elseif (fe.type == "tree" or fe.type == "simple-entity")
              and fe.prototype and fe.prototype.mineable_properties and fe.prototype.mineable_properties.minable
            then
              obs = fe
            elseif fe.force == force and fe.type ~= "character" and fe.type ~= "entity-ghost" and fe.type ~= "tile-ghost" then
              has_other_building = true
            end
          end
        end
        if not has_loader then
          if obs then
            gaps_total = gaps_total + 1
            if #obstacle_gaps < sample_limit then
              obstacle_gaps[#obstacle_gaps + 1] = {
                kind = "rock_or_tree_blocking",
                belt_unit_number = e.unit_number,
                belt_position = MCP.P(e.position),
                direction = MCP.dir(e.direction),
                gap_position = { x = fx + 0.5, y = fy + 0.5 },
                obstacle = { name = obs.name, type = obs.type, position = MCP.P(obs.position) },
              }
            end
          elseif is_aligned_next and not has_other_building then
            gaps_total = gaps_total + 1
            if #obstacle_gaps < sample_limit then
              obstacle_gaps[#obstacle_gaps + 1] = {
                kind = "one_tile_gap",
                belt_unit_number = e.unit_number,
                belt_position = MCP.P(e.position),
                direction = MCP.dir(e.direction),
                gap_position = { x = fx + 0.5, y = fy + 0.5 },
                next_belt_position = MCP.P(two_ahead.position),
              }
            end
          elseif total_items > 0 and not pickup_tiles[tkey(tx, ty)] and not has_other_building then
            dead_end_total = dead_end_total + 1
            if #dead_ends < sample_limit then
              dead_ends[#dead_ends + 1] = {
                unit_number = e.unit_number,
                name = e.name,
                position = pos,
                direction = MCP.dir(e.direction),
                items = all_items,
              }
            end
          end
        end
      end
    end
  end
  ::continue_belt::
end

-- 4) Audit own-force underground-belt ghosts for unpaired / double-input ghost mistakes BEFORE bots finish building
local unpaired_ug_ghosts = {}
local unpaired_ug_ghosts_total = 0
if not only_mixed then
  pcall(function()
    local gflt = { force = force, type = "entity-ghost", ghost_type = "underground-belt" }
    if area then gflt.area = area end
    local graw = surface.find_entities_filtered(gflt)
    if #graw > 0 then
      local ghosts = {}
      local by_name_dir = {}
      for i = 1, #graw do
        local g = graw[i]
        if g.valid and (not fair or MCP.can_see(surface, force, g)) then
          local btg = "input"
          pcall(function() btg = g.belt_to_ground_type or "input" end)
          local gname = g.ghost_name
          local gdir = g.direction
          local gpos = g.position
          local proto = prototypes.entity[gname]
          local max_d = 5
          pcall(function()
            if proto and proto.max_underground_distance then
              max_d = proto.max_underground_distance
            end
          end)
          local rec = {
            entity = g,
            name = gname,
            direction = gdir,
            btg = btg,
            tx = math.floor(gpos.x),
            ty = math.floor(gpos.y),
            pos = MCP.P(gpos),
            max_d = max_d,
            is_ghost = true,
          }
          ghosts[#ghosts + 1] = rec
          local k = gname .. ":" .. tostring(gdir)
          by_name_dir[k] = by_name_dir[k] or {}
          by_name_dir[k][#by_name_dir[k] + 1] = rec
        end
      end
      -- Also include built underground-belts so a ghost paired with an already-built partner is NOT falsely flagged!
      for i = 1, #belts do
        local b = belts[i]
        if b.valid and b.type == "underground-belt" then
          local btg = "input"
          pcall(function() btg = b.belt_to_ground_type or "input" end)
          local k = b.name .. ":" .. tostring(b.direction)
          if by_name_dir[k] then
            by_name_dir[k][#by_name_dir[k] + 1] = {
              entity = b,
              name = b.name,
              direction = b.direction,
              btg = btg,
              tx = math.floor(b.position.x),
              ty = math.floor(b.position.y),
              pos = MCP.P(b.position),
              is_ghost = false,
            }
          end
        end
      end
      for _, gr in ipairs(ghosts) do
        local dx, dy = dir_delta(gr.direction)
        local step_x = (gr.btg == "input") and dx or -dx
        local step_y = (gr.btg == "input") and dy or -dy
        local want_btg = (gr.btg == "input") and "output" or "input"
        local k = gr.name .. ":" .. tostring(gr.direction)
        local cands = by_name_dir[k] or {}
        local best_d, best_cand = nil, nil
        for _, cand in ipairs(cands) do
          if cand ~= gr then
            local rx = cand.tx - gr.tx
            local ry = cand.ty - gr.ty
            local along = rx * step_x + ry * step_y
            local perp = math.abs(rx * step_y - ry * step_x)
            if perp == 0 and along >= 1 and along <= gr.max_d then
              if best_d == nil or along < best_d then
                best_d = along
                best_cand = cand
              end
            end
          end
        end
        if not (best_cand and best_cand.btg == want_btg) then
          unpaired_ug_ghosts_total = unpaired_ug_ghosts_total + 1
          if #unpaired_ug_ghosts < sample_limit then
            unpaired_ug_ghosts[#unpaired_ug_ghosts + 1] = {
              name = gr.name,
              position = gr.pos,
              direction = MCP.dir(gr.direction),
              belt_to_ground_type = gr.btg,
              expected_pair_type = want_btg,
              same_type_conflict_at = (best_cand and best_cand.btg == gr.btg) and best_cand.pos or nil,
            }
          end
        end
      end
    end
  end)
end

local hints = {}
if head_on_total > 0 then
  hints[#hints + 1] = string.format("%d head-on belt collision(s) detected -> fix direction via ai_rotate!", head_on_total)
end
if unpaired_total > 0 then
  hints[#hints + 1] = string.format("%d unpaired underground-belt(s) -> place missing matching input/output pair or remove orphan.", unpaired_total)
end
if unpaired_ug_ghosts_total > 0 then
  hints[#hints + 1] = string.format("%d unpaired underground-belt ghost(s) (e.g. double-input ghost pair) -> ensure blueprint uses type='output' (or belt_to_ground_type='output') on the exit hood!", unpaired_ug_ghosts_total)
end
if contaminated_total > 0 then
  hints[#hints + 1] = string.format("%d belt tile(s) have single-lane contamination (2+ item types in one lane) -> clean in-place with ai_flush_belt!", contaminated_total)
end
if gaps_total > 0 then
  hints[#hints + 1] = string.format("%d belt gap(s) / rock-blocked belt end(s) -> clear obstacle with ai_mine and bridge gap with ai_place.", gaps_total)
end
if dead_end_total > 0 then
  hints[#hints + 1] = string.format("%d loaded dead-end belt(s) with no downstream receiver -> connect belt or add inserter.", dead_end_total)
end
if consumer_mismatch_total > 0 then
  hints[#hints + 1] = string.format("%d feeder belt tile(s) carry foreign items rejected by starved consumer(s) -> remove upstream source and flush in-place with ai_flush_belt!", consumer_mismatch_total)
end
if #raw > MAX_SCAN then
  hints[#hints + 1] = string.format("Belt scan truncated at %d/%d entities -> pass area/position+radius to audit specific zones.", #belts, #raw)
end

local total_defects = head_on_total + unpaired_total + unpaired_ug_ghosts_total + contaminated_total + gaps_total + consumer_mismatch_total
return {
  ok = true,
  surface = surface.name,
  fast_path = only_mixed and "only_mixed_lanes" or nil,
  belts_scanned = scanned_count,
  belts_total = #raw,
  truncated = (#raw > MAX_SCAN or early_stopped) or nil,
  healthy = (total_defects == 0),
  total_issues = total_defects,
  summary = {
    head_on_belts = head_on_total,
    unpaired_underground_belts = unpaired_total,
    unpaired_underground_ghosts = (unpaired_ug_ghosts_total > 0) and unpaired_ug_ghosts_total or nil,
    contaminated_lanes = contaminated_total,
    obstacle_or_1tile_gaps = gaps_total,
    dead_end_loaded_belts = dead_end_total,
    consumer_belt_mismatches = consumer_mismatch_total,
    starved_shared_lanes_filtered = (starved_shared_lanes_filtered > 0) and starved_shared_lanes_filtered or nil,
  },
  head_on_belts = MCP.arr(head_on),
  unpaired_underground_belts = MCP.arr(unpaired_ug),
  unpaired_underground_ghosts = (#unpaired_ug_ghosts > 0) and MCP.arr(unpaired_ug_ghosts) or nil,
  contaminated_lanes = MCP.arr(contaminated),
  obstacle_gaps = MCP.arr(obstacle_gaps),
  dead_end_loaded_belts = MCP.arr(dead_ends),
  consumer_belt_mismatches = MCP.arr(consumer_mismatches),
  hints = MCP.arr(hints),
}
