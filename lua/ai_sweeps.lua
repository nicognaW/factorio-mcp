-- ai_sweeps: Fair-play planners for `ai_fetch_items`, `ai_maintenance_sweep`, and `ai_wait(until_events=...)`.
-- Strictly zero-cheat: reads only charted own-force entities/containers; Rust executes all physical walking,
-- transfers, repairs, and item deductions through real AI Engineer character reach.
local action = args.action
if type(action) ~= "string" or action == "" then MCP.err("ai_sweeps action is required") end

local surface = MCP.surface(args)
local force = MCP.force(args)
local fair = args._fair_play == true
local agent_id = args.agent_id or "ai"
local agents = storage and storage.__factorio_mcp_agents
local rec = agents and agents[agent_id]
local c = rec and rec.entity and rec.entity.valid and rec.entity or nil

-- ==================== FETCH PLAN (FOR ai_fetch_items) ====================
if action == "fetch_plan" then
  if not c then MCP.err("AI Engineer '" .. tostring(agent_id) .. "' is not spawned yet. Call ai_spawn first.") end
  surface = c.surface
  force = c.force
  local req_items = args.items
  if type(req_items) ~= "table" or next(req_items) == nil then
    MCP.err("ai_fetch_items requires `items: {item_name: count}` or blueprint_string")
  end
  local radius = math.max(8, math.min(512, tonumber(args.radius) or 256))
  local ainv = c.get_main_inventory()

  -- Calculate exact deficit after subtracting items already in AI Engineer's backpack.
  -- Optional `round_to_stacks=true` / `extra_stacks=N` (or count-free array `items`):
  -- round requested totals up to full native `stack_size` multiples (`max(min_stacks, ceil(want/ss)) + extra_stacks`)
  -- within available free backpack slots so ONE mall trip restocks whole stacks instead of ping-ponging!
  local extra_stacks = math.max(0, math.min(4, math.floor(tonumber(args.extra_stacks) or 0)))
  local round_to_stacks = (args.round_to_stacks == true) or (extra_stacks > 0)
  local min_stacks = math.max(1, math.min(6, math.floor(tonumber(args.min_stacks) or 1)))
  local free_slots = (ainv and ainv.valid) and ainv.count_empty_stacks() or 0
  local reserved_extra_slots = 0
  local rounded_up = {}
  local needed = {}
  local already_had = {}
  local total_needed = 0
  for iname, cnt in pairs(req_items) do
    local want = math.max(0, math.floor(tonumber(cnt) or 0))
    if want > 0 then
      local have = (ainv and ainv.valid) and ainv.get_item_count(iname) or 0
      if round_to_stacks then
        local ip = prototypes.item and prototypes.item[iname]
        local ss = (ip and ip.stack_size and ip.stack_size >= 1) and ip.stack_size or nil
        if ss then
          local base_stacks = math.max(min_stacks, math.ceil(want / ss))
          local target_stacks = base_stacks + extra_stacks
          local target_want = target_stacks * ss
          if target_want > want then
            local extra_slots = math.max(0, math.ceil(target_want / ss) - math.ceil(math.max(have, want) / ss))
            if extra_slots == 0 or (reserved_extra_slots + extra_slots) <= math.max(0, free_slots - 4) then
              reserved_extra_slots = reserved_extra_slots + extra_slots
              rounded_up[iname] = { requested = want, target_total = target_want, stack_size = ss, stacks = target_stacks }
              want = target_want
            elseif extra_stacks > 0 then
              -- If extra_stacks didn't fit in free slots, still try base whole-stack alignment first
              local fallback_want = base_stacks * ss
              if fallback_want > want then
                local fb_slots = math.max(0, math.ceil(fallback_want / ss) - math.ceil(math.max(have, want) / ss))
                if fb_slots == 0 or (reserved_extra_slots + fb_slots) <= math.max(0, free_slots - 4) then
                  reserved_extra_slots = reserved_extra_slots + fb_slots
                  rounded_up[iname] = { requested = want, target_total = fallback_want, stack_size = ss, stacks = base_stacks }
                  want = fallback_want
                end
              end
            end
          end
        end
      end
      already_had[iname] = math.min(have, want)
      if have < want then
        needed[iname] = want - have
        total_needed = total_needed + (want - have)
      end
    end
  end

  if total_needed == 0 then
    return {
      ok = true,
      already_satisfied = true,
      already_had = already_had,
      rounded_up = next(rounded_up) and rounded_up or nil,
      stops = MCP.arr({}),
      still_missing = {},
    }
  end

  -- Scan charted own-force storage/mall containers (NEVER steals from machines/boilers!)
  local scan_area = { { c.position.x - radius, c.position.y - radius }, { c.position.x + radius, c.position.y + radius } }
  local containers = surface.find_entities_filtered({
    force = force,
    type = { "container", "logistic-container" },
    area = scan_area,
  })

  -- Explicit caller exclusion lists (unit_numbers and/or {x, y, radius?} positions)
  local excl_units = {}
  if type(args.exclude_unit_numbers) == "table" then
    for _, u in ipairs(args.exclude_unit_numbers) do
      local un = tonumber(u)
      if un then excl_units[math.floor(un)] = true end
    end
  end
  local excl_pos = {}
  if type(args.exclude_positions) == "table" then
    for _, ep in ipairs(args.exclude_positions) do
      if type(ep) == "table" then
        local ex = tonumber(ep.x or ep[1])
        local ey = tonumber(ep.y or ep[2])
        local er = math.max(0.5, tonumber(ep.radius) or 1.5)
        if ex and ey then excl_pos[#excl_pos + 1] = { x = ex, y = ey, r2 = er * er } end
      end
    end
  end

  -- Protect dedicated production/defense feeder chests by default (`skip_feeder_chests=true`):
  -- a chest with an outgoing inserter feeding a machine, boiler, turret, lab, or belt is a process
  -- seed/feed chest (NOT a mall storage chest) and must not be drained!
  local skip_feeders = (args.skip_feeder_chests ~= false)
  local feeder_chests = {}
  if skip_feeders and #containers > 0 then
    pcall(function()
      local FEED_TARGETS = {
        ["assembling-machine"] = true, ["furnace"] = true, ["boiler"] = true,
        ["lab"] = true, ["reactor"] = true, ["rocket-silo"] = true,
        ["ammo-turret"] = true, ["artillery-turret"] = true,
        ["transport-belt"] = true, ["underground-belt"] = true, ["splitter"] = true,
        ["loader"] = true, ["loader-1x1"] = true,
        ["generator"] = true, ["burner-generator"] = true, ["agricultural-tower"] = true,
      }
      local container_by_tile = {}
      local function ctkey(tx, ty) return tx * 100000 + ty end
      for _, ch in ipairs(containers) do
        if ch.valid and ch.unit_number then
          container_by_tile[ctkey(math.floor(ch.position.x), math.floor(ch.position.y))] = ch
        end
      end
      local ins_list = surface.find_entities_filtered({
        force = force,
        type = "inserter",
        area = { { scan_area[1][1] - 3, scan_area[1][2] - 3 }, { scan_area[2][1] + 3, scan_area[2][2] + 3 } },
      })
      for _, ins in ipairs(ins_list) do
        if ins.valid then
          local src = ins.pickup_target
          if (not src or not src.valid) and ins.pickup_position then
            src = container_by_tile[ctkey(math.floor(ins.pickup_position.x), math.floor(ins.pickup_position.y))]
          end
          if src and src.valid and src.unit_number and (src.type == "container" or src.type == "logistic-container") then
            local dst = ins.drop_target
            if (not dst or not dst.valid) and ins.drop_position then
              local dp = ins.drop_position
              local dlist = surface.find_entities_filtered({
                force = force,
                area = { { dp.x - 0.35, dp.y - 0.35 }, { dp.x + 0.35, dp.y + 0.35 } },
              })
              for _, de in ipairs(dlist) do
                if de.valid and de.unit_number ~= src.unit_number and FEED_TARGETS[de.type] then
                  dst = de
                  break
                end
              end
            end
            if dst and dst.valid and FEED_TARGETS[dst.type] then
              local flist = feeder_chests[src.unit_number]
              if not flist then
                flist = {}
                feeder_chests[src.unit_number] = flist
              end
              if #flist < 4 then flist[#flist + 1] = dst.name end
            end
          end
        end
      end
    end)
  end

  local chest_pool = {}
  local skipped_unsafe = {}
  local skipped_feeders = {}
  local skipped_excluded = {}
  for _, ch in ipairs(containers) do
    if ch.valid and ch.unit_number and (not fair or MCP.can_see(surface, force, ch)) then
      local inv = ch.get_inventory(defines.inventory.chest)
      if inv and inv.valid then
        local avail = {}
        local useful = false
        for iname, rem in pairs(needed) do
          if rem > 0 then
            local cnt = inv.get_item_count(iname)
            if cnt > 0 then
              avail[iname] = cnt
              useful = true
            end
          end
        end
        if useful then
          local is_excl = excl_units[ch.unit_number] == true
          if not is_excl and #excl_pos > 0 then
            for _, ep in ipairs(excl_pos) do
              local dx = ch.position.x - ep.x
              local dy = ch.position.y - ep.y
              if (dx * dx + dy * dy) <= ep.r2 then is_excl = true; break end
            end
          end
          if is_excl then
            skipped_excluded[#skipped_excluded + 1] = {
              unit_number = ch.unit_number,
              name = ch.name,
              x = MCP.round(ch.position.x, 2),
              y = MCP.round(ch.position.y, 2),
              avail = avail,
            }
          elseif feeder_chests[ch.unit_number] then
            skipped_feeders[#skipped_feeders + 1] = {
              unit_number = ch.unit_number,
              name = ch.name,
              x = MCP.round(ch.position.x, 2),
              y = MCP.round(ch.position.y, 2),
              feeds = MCP.arr(feeder_chests[ch.unit_number]),
              avail = avail,
            }
          else
          -- Fair-play safety filter: skip distant chests (requiring walking) with visible/charted enemies within 24 tiles
          local danger_enemy = nil
          local d_self = math.sqrt((ch.position.x - c.position.x)^2 + (ch.position.y - c.position.y)^2)
          local reach_now = 10
          pcall(function() reach_now = c.reach_distance or 10 end)
          if d_self > (reach_now - 0.5) then
            pcall(function()
              local ens = surface.find_entities_filtered({
                position = ch.position,
                radius = 24,
                force = "enemy",
                type = { "unit-spawner", "turret", "unit" },
              })
              for _, en in ipairs(ens) do
                if en.valid and MCP.can_see(surface, force, en) then
                  danger_enemy = en.name
                  break
                end
              end
            end)
          end
          if danger_enemy then
            skipped_unsafe[#skipped_unsafe + 1] = {
              unit_number = ch.unit_number,
              name = ch.name,
              x = MCP.round(ch.position.x, 2),
              y = MCP.round(ch.position.y, 2),
              nearby_enemy = danger_enemy,
            }
          else
            chest_pool[#chest_pool + 1] = {
              unit_number = ch.unit_number,
              name = ch.name,
              x = MCP.round(ch.position.x, 2),
              y = MCP.round(ch.position.y, 2),
              avail = avail,
            }
          end
          end
        end
      end
    end
  end

  -- Nearest-neighbor TSP greedily picking chests that fulfill remaining needed items
  local stops = {}
  local rem_need = {}
  for k, v in pairs(needed) do rem_need[k] = v end
  local used = {}
  local cur_x, cur_y = c.position.x, c.position.y

  for _ = 1, math.min(#chest_pool, 32) do
    local best_i, best_d2 = nil, math.huge
    for i = 1, #chest_pool do
      if not used[i] then
        local has_any = false
        for k, r in pairs(rem_need) do
          if r > 0 and (chest_pool[i].avail[k] or 0) > 0 then has_any = true break end
        end
        if has_any then
          local d2 = (chest_pool[i].x - cur_x)^2 + (chest_pool[i].y - cur_y)^2
          if d2 < best_d2 then best_d2 = d2; best_i = i end
        end
      end
    end
    if not best_i then break end
    used[best_i] = true
    local ch = chest_pool[best_i]
    local take_map = {}
    for k, r in pairs(rem_need) do
      if r > 0 and (ch.avail[k] or 0) > 0 then
        local take_n = math.min(r, ch.avail[k])
        take_map[k] = take_n
        rem_need[k] = r - take_n
      end
    end
    stops[#stops + 1] = {
      unit_number = ch.unit_number,
      name = ch.name,
      x = ch.x,
      y = ch.y,
      take = take_map,
    }
    cur_x, cur_y = ch.x, ch.y
  end

  local still_missing = {}
  local any_missing = false
  for k, r in pairs(rem_need) do
    if r > 0 then
      still_missing[k] = r
      any_missing = true
    end
  end

  -- Optional opt-in fallback (`allow_assembler_output_fallback=true`): for cold-start / empty mall chests,
  -- pull remaining deficit ONLY from charted own-force assembling-machine/furnace `get_output_inventory()`
  -- (never touches input or fuel slots; prefers full_output machines first and respects exclusions & enemy guard).
  local machine_output_stops = 0
  if any_missing and args.allow_assembler_output_fallback == true and #stops < 32 then
    local mach_pool = {}
    local machines = surface.find_entities_filtered({
      force = force,
      type = { "assembling-machine", "furnace" },
      area = scan_area,
    })
    local reach_now = 10
    pcall(function() reach_now = c.reach_distance or 10 end)
    for _, m in ipairs(machines) do
      if m.valid and m.unit_number and (not fair or MCP.can_see(surface, force, m)) then
        local oinv = nil
        pcall(function() oinv = m.get_output_inventory() end)
        if oinv and oinv.valid then
          local avail = {}
          local useful = false
          for iname, rem in pairs(rem_need) do
            if rem > 0 then
              local cnt = oinv.get_item_count(iname)
              if cnt > 0 then
                avail[iname] = cnt
                useful = true
              end
            end
          end
          if useful then
            local is_excl = excl_units[m.unit_number] == true
            if not is_excl and #excl_pos > 0 then
              for _, ep in ipairs(excl_pos) do
                local dx = m.position.x - ep.x
                local dy = m.position.y - ep.y
                if (dx * dx + dy * dy) <= ep.r2 then is_excl = true; break end
              end
            end
            if not is_excl then
              local danger_enemy = nil
              local d_self = math.sqrt((m.position.x - c.position.x)^2 + (m.position.y - c.position.y)^2)
              if d_self > (reach_now - 0.5) then
                pcall(function()
                  local ens = surface.find_entities_filtered({
                    position = m.position,
                    radius = 24,
                    force = "enemy",
                    type = { "unit-spawner", "turret", "unit" },
                  })
                  for _, en in ipairs(ens) do
                    if en.valid and MCP.can_see(surface, force, en) then
                      danger_enemy = en.name
                      break
                    end
                  end
                end)
              end
              if not danger_enemy then
                local is_full = false
                pcall(function() is_full = (m.status == defines.entity_status.full_output) end)
                mach_pool[#mach_pool + 1] = {
                  unit_number = m.unit_number,
                  name = m.name,
                  x = MCP.round(m.position.x, 2),
                  y = MCP.round(m.position.y, 2),
                  avail = avail,
                  full_output = is_full,
                }
              end
            end
          end
        end
      end
    end

    local mused = {}
    local max_extra = math.min(#mach_pool, 32 - #stops)
    for _ = 1, max_extra do
      local best_i, best_rank = nil, math.huge
      for i = 1, #mach_pool do
        if not mused[i] then
          local has_any = false
          for k, r in pairs(rem_need) do
            if r > 0 and (mach_pool[i].avail[k] or 0) > 0 then has_any = true; break end
          end
          if has_any then
            local d2 = (mach_pool[i].x - cur_x)^2 + (mach_pool[i].y - cur_y)^2
            -- Prefer backed-up full_output machines first (strong discount), then nearest-neighbor
            local rank = mach_pool[i].full_output and (d2 * 0.25) or (d2 + 10000)
            if rank < best_rank then best_rank = rank; best_i = i end
          end
        end
      end
      if not best_i then break end
      mused[best_i] = true
      local m = mach_pool[best_i]
      local take_map = {}
      for k, r in pairs(rem_need) do
        if r > 0 and (m.avail[k] or 0) > 0 then
          local take_n = math.min(r, m.avail[k])
          take_map[k] = take_n
          rem_need[k] = r - take_n
        end
      end
      stops[#stops + 1] = {
        unit_number = m.unit_number,
        name = m.name,
        x = m.x,
        y = m.y,
        take = take_map,
        source = "machine_output",
      }
      machine_output_stops = machine_output_stops + 1
      cur_x, cur_y = m.x, m.y
    end

    still_missing = {}
    for k, r in pairs(rem_need) do
      if r > 0 then still_missing[k] = r end
    end
  end

  local est_tiles = 0
  local px, py = c.position.x, c.position.y
  for _, st in ipairs(stops) do
    est_tiles = est_tiles + math.sqrt((st.x - px)^2 + (st.y - py)^2)
    px, py = st.x, st.y
  end
  local run_tps = MCP.agent_run_speed(c)

  return {
    ok = true,
    already_satisfied = false,
    already_had = already_had,
    rounded_up = next(rounded_up) and rounded_up or nil,
    stops = MCP.arr(stops),
    still_missing = still_missing,
    machine_output_stops = (machine_output_stops > 0) and machine_output_stops or nil,
    skipped_unsafe_chests = (#skipped_unsafe > 0) and MCP.arr(skipped_unsafe) or nil,
    skipped_feeder_chests = (#skipped_feeders > 0) and MCP.arr(skipped_feeders) or nil,
    skipped_excluded_chests = (#skipped_excluded > 0) and MCP.arr(skipped_excluded) or nil,
    est_walk_tiles = MCP.round(est_tiles, 1),
    est_walk_secs = MCP.est_walk_secs(est_tiles, run_tps),
  }
end

-- ==================== MAINTENANCE SWEEP PLAN (FOR ai_maintenance_sweep) ====================
if action == "maint_plan" then
  if not c then MCP.err("AI Engineer '" .. tostring(agent_id) .. "' is not spawned yet. Call ai_spawn first.") end
  surface = c.surface
  force = c.force
  local radius = math.max(8, math.min(300, tonumber(args.radius) or 160))
  local max_actions = math.max(1, math.min(48, math.floor(tonumber(args.max_actions) or 24)))
  local ainv = c.get_main_inventory()
  local area = { { c.position.x - radius, c.position.y - radius }, { c.position.x + radius, c.position.y + radius } }

  local fuel_item = args.fuel_item or "coal"
  local ammo_item = args.ammo_item
  if not ammo_item then
    if ainv and ainv.get_item_count("uranium-rounds-magazine") > 0 then
      ammo_item = "uranium-rounds-magazine"
    elseif ainv and ainv.get_item_count("piercing-rounds-magazine") > 0 then
      ammo_item = "piercing-rounds-magazine"
    else
      ammo_item = "firearm-magazine"
    end
  end
  local rem_fuel = ainv and ainv.get_item_count(fuel_item) or 0
  local rem_ammo = ainv and ainv.get_item_count(ammo_item) or 0
  local have_repair = ainv and ainv.get_item_count("repair-pack") or 0

  local tasks = {}
  local skipped = {}

  -- 1. P0 Boilers out of fuel / low fuel (budget remaining backpack fuel so we never walk to boilers empty-handed)
  if args.refuel_boilers ~= false then
    local boilers = surface.find_entities_filtered({ force = force, type = "boiler", area = area })
    local need_boilers = {}
    for _, b in ipairs(boilers) do
      if b.valid and b.unit_number and (not fair or MCP.can_see(surface, force, b)) then
        local cur_f = 0
        pcall(function()
          local fi = b.get_fuel_inventory()
          if fi and fi.valid then
            for _, it in pairs(fi.get_contents()) do cur_f = cur_f + (it.count or 0) end
          end
        end)
        if cur_f < 5 then
          need_boilers[#need_boilers + 1] = { e = b, cur = cur_f }
        end
      end
    end
    table.sort(need_boilers, function(a, b) return a.cur < b.cur end)
    for idx, row in ipairs(need_boilers) do
      local b = row.e
      if rem_fuel >= 1 then
        local left_b = #need_boilers - idx + 1
        local share = math.max(1, math.min(10, math.floor(rem_fuel / left_b)))
        local put_n = math.min(rem_fuel, (rem_fuel >= left_b * 10) and 10 or share)
        rem_fuel = rem_fuel - put_n
        tasks[#tasks + 1] = {
          kind = "refuel_boiler", priority = 1, unit_number = b.unit_number, name = b.name,
          x = MCP.round(b.position.x, 2), y = MCP.round(b.position.y, 2),
          put = { [fuel_item] = put_n },
        }
      else
        skipped[#skipped + 1] = { kind = "refuel_boiler", reason = "missing_" .. fuel_item, unit_number = b.unit_number, position = MCP.P(b.position) }
      end
    end
  end

  -- 2. P0 Empty / low-ammo turrets (default min_turret_ammo = 10, aligned with factory_health_check low_ammo_turrets;
  --    prioritizes empty turrets first and budgets remaining magazines fairly across all needy turrets)
  local min_turret_ammo = math.max(1, math.min(200, math.floor(tonumber(args.min_turret_ammo) or 10)))
  if args.restock_turrets ~= false then
    local turrets = surface.find_entities_filtered({ force = force, type = "ammo-turret", area = area })
    local need_turrets = {}
    for _, t in ipairs(turrets) do
      if t.valid and t.unit_number and (not fair or MCP.can_see(surface, force, t)) then
        local cur_a = 0
        pcall(function()
          local ti = t.get_inventory(defines.inventory.turret_ammo)
          if ti and ti.valid then
            for _, it in pairs(ti.get_contents()) do cur_a = cur_a + (it.count or 0) end
          end
        end)
        if cur_a < min_turret_ammo then
          need_turrets[#need_turrets + 1] = { e = t, cur = cur_a }
        end
      end
    end
    table.sort(need_turrets, function(a, b) return a.cur < b.cur end)
    local target_ammo = math.max(15, min_turret_ammo + 10)
    for idx, row in ipairs(need_turrets) do
      local t = row.e
      local cur_a = row.cur
      local need_a = math.max(1, target_ammo - cur_a)
      if rem_ammo >= 1 then
        local left_t = #need_turrets - idx + 1
        local fair_cap = math.max(1, math.floor(rem_ammo / left_t))
        local put_n = math.min(rem_ammo, math.min(need_a, math.max(fair_cap, math.min(5, rem_ammo))))
        if rem_ammo >= left_t * need_a then put_n = need_a end
        rem_ammo = rem_ammo - put_n
        tasks[#tasks + 1] = {
          kind = "restock_turret", priority = 1, unit_number = t.unit_number, name = t.name,
          x = MCP.round(t.position.x, 2), y = MCP.round(t.position.y, 2),
          put = { [ammo_item] = put_n },
        }
      else
        skipped[#skipped + 1] = { kind = "restock_turret", reason = "missing_" .. ammo_item, unit_number = t.unit_number, position = MCP.P(t.position) }
      end
    end
  end

  -- 3. P0 Damaged own-force buildings (default < 99% HP so lightly damaged turrets aren't left unrepaired).
  --    Fair-play commute guards:
  --    - `skip_bot_covered_repairs` (default true): skip non-critical (>=25% HP) repairs already covered by
  --      a roboport network that has both construction bots and repair-packs (and report network gaps!).
  --    - `skip_isolated_minor_far_repairs` (default true): avoid walking >45 tiles for a single lightly
  --      damaged (>=65% HP) isolated building with no other nearby maintenance tasks within 25 tiles.
  local repair_ratio = tonumber(args.repair_health_ratio)
  if repair_ratio == nil then repair_ratio = 0.99 end
  repair_ratio = math.max(0.1, math.min(0.9999, repair_ratio))
  local skip_bot_covered = (args.skip_bot_covered_repairs ~= false)
  local skip_isolated_far = (args.skip_isolated_minor_far_repairs ~= false)
  local far_repair_dist = math.max(15, tonumber(args.far_repair_distance) or 45)
  local skipped_bot_covered = {}
  local skipped_far_repairs = {}
  local bot_repair_gaps_map = {}
  if args.repair_damaged ~= false then
    local all_e = surface.find_entities_filtered({ force = force, area = area })
    for _, e in ipairs(all_e) do
      if e.valid and e.unit_number and e.type ~= "character" and e.max_health and e.max_health > 0 and e.health < e.max_health * repair_ratio then
        if not fair or MCP.can_see(surface, force, e) then
          local hp_ratio = e.health / e.max_health
          local bot_covered = false
          pcall(function()
            local ln = surface.find_logistic_network_by_position(e.position, force)
            if ln and ln.valid then
              local bots = ln.all_construction_robots or 0
              local rpacks = ln.get_item_count("repair-pack") or 0
              if bots > 0 and rpacks > 0 then
                bot_covered = true
              else
                local lid = tostring(ln.network_id or 0)
                local gap = bot_repair_gaps_map[lid]
                if not gap then
                  gap = {
                    network_id = ln.network_id,
                    construction_robots = bots,
                    repair_packs = rpacks,
                    damaged_in_network = 0,
                    sample_position = MCP.P(e.position),
                  }
                  bot_repair_gaps_map[lid] = gap
                end
                gap.damaged_in_network = gap.damaged_in_network + 1
              end
            end
          end)
          if skip_bot_covered and bot_covered and hp_ratio >= 0.25 then
            skipped_bot_covered[#skipped_bot_covered + 1] = {
              unit_number = e.unit_number,
              name = e.name,
              position = MCP.P(e.position),
              hp_ratio = MCP.round(hp_ratio, 3),
            }
          elseif have_repair >= 1 then
            tasks[#tasks + 1] = {
              kind = "repair", priority = 2, unit_number = e.unit_number, name = e.name,
              x = MCP.round(e.position.x, 2), y = MCP.round(e.position.y, 2),
              hp_ratio = MCP.round(hp_ratio, 3),
            }
          else
            skipped[#skipped + 1] = { kind = "repair", reason = "missing_repair_pack", unit_number = e.unit_number, position = MCP.P(e.position) }
          end
        end
      end
    end
  end

  -- 4. P1 Jammed inserters (clear held_stack)
  if args.clear_jammed_inserters ~= false then
    local ins_list = surface.find_entities_filtered({ force = force, type = "inserter", area = area })
    for _, ins in ipairs(ins_list) do
      if ins.valid and ins.unit_number and (not fair or MCP.can_see(surface, force, ins)) then
        if MCP.inspect_inserter_jam(ins) then
          tasks[#tasks + 1] = {
            kind = "unjam_inserter", priority = 3, unit_number = ins.unit_number, name = ins.name,
            x = MCP.round(ins.position.x, 2), y = MCP.round(ins.position.y, 2),
          }
        end
      end
    end
  end

  -- 5. P1 Contaminated belts feeding starved machines (selective in-place flush)
  if args.flush_contaminated_belts ~= false then
    local starved = surface.find_entities_filtered({
      force = force,
      type = { "assembling-machine", "furnace" },
      area = area,
    })
    local seen_b = {}
    for _, m in ipairs(starved) do
      if m.valid and (m.status == defines.entity_status.item_ingredient_shortage or m.status == defines.entity_status.no_ingredients) then
        local sd = MCP.diagnose_starved_machine(surface, force, m, false)
        if sd and sd.contaminated_belts then
          for _, cb in ipairs(sd.contaminated_belts) do
            if cb.belt_unit_number and not seen_b[cb.belt_unit_number] and type(cb.unexpected_items) == "table" then
              seen_b[cb.belt_unit_number] = true
              local bad = {}
              for k, _ in pairs(cb.unexpected_items) do bad[#bad + 1] = k end
              if #bad > 0 then
                tasks[#tasks + 1] = {
                  kind = "flush_belt", priority = 4, unit_number = cb.belt_unit_number, name = cb.belt_name or "transport-belt",
                  x = cb.belt_position.x, y = cb.belt_position.y,
                  items = MCP.arr(bad),
                }
              end
            end
          end
        end
      end
    end
  end

  -- Defer isolated lightly-damaged far-away repairs (dist > far_repair_dist, HP >= 65%, no other task within 25 tiles)
  -- so the AI Engineer never walks 100+ tiles round-trip just to patch 1 lightly-scratched turret.
  if skip_isolated_far and #tasks > 0 then
    local filtered = {}
    local cluster_r2 = 25 * 25
    for i = 1, #tasks do
      local tk = tasks[i]
      local defer_far = false
      if tk.kind == "repair" and (tk.hp_ratio or 0) >= 0.65 then
        local d_agent = math.sqrt((tk.x - c.position.x)^2 + (tk.y - c.position.y)^2)
        if d_agent > far_repair_dist then
          local has_neighbor = false
          for j = 1, #tasks do
            if j ~= i then
              local dx = tasks[j].x - tk.x
              local dy = tasks[j].y - tk.y
              if (dx * dx + dy * dy) <= cluster_r2 then
                has_neighbor = true
                break
              end
            end
          end
          if not has_neighbor then
            defer_far = true
            skipped_far_repairs[#skipped_far_repairs + 1] = {
              unit_number = tk.unit_number,
              name = tk.name,
              position = { x = tk.x, y = tk.y },
              hp_ratio = tk.hp_ratio,
              distance = MCP.round(d_agent, 1),
              reason = "isolated_minor_far_repair",
            }
          end
        end
      end
      if not defer_far then
        filtered[#filtered + 1] = tk
      end
    end
    tasks = filtered
  end

  local bot_repair_gaps = {}
  for _, gap in pairs(bot_repair_gaps_map) do
    if gap.construction_robots == 0 and gap.repair_packs == 0 then
      gap.hint = "Roboport network covers damaged building(s) but has 0 construction robots and 0 repair-packs — insert construction-robots into roboports and feed repair-packs into a passive-provider-chest."
    elseif gap.repair_packs == 0 then
      gap.hint = "Roboport network covers damaged building(s) but has 0 repair-packs in logistic chests — connect your repair-pack output to a passive-provider-chest so bots auto-repair!"
    else
      gap.hint = "Roboport network has repair-packs but 0 construction robots — add construction-robots to a roboport."
    end
    bot_repair_gaps[#bot_repair_gaps + 1] = gap
  end

  -- Order by priority tier, and nearest-neighbor within each priority tier
  table.sort(tasks, function(a, b) return a.priority < b.priority end)
  local ordered = {}
  local used = {}
  local cur_x, cur_y = c.position.x, c.position.y
  for prio = 1, 4 do
    while #ordered < max_actions do
      local best_i, best_d2 = nil, math.huge
      for i = 1, #tasks do
        if not used[i] and tasks[i].priority == prio then
          local d2 = (tasks[i].x - cur_x)^2 + (tasks[i].y - cur_y)^2
          if d2 < best_d2 then best_d2 = d2; best_i = i end
        end
      end
      if not best_i then break end
      used[best_i] = true
      ordered[#ordered + 1] = tasks[best_i]
      cur_x, cur_y = tasks[best_i].x, tasks[best_i].y
    end
  end

  local est_tiles = 0
  local px, py = c.position.x, c.position.y
  for _, tk in ipairs(ordered) do
    est_tiles = est_tiles + math.sqrt((tk.x - px)^2 + (tk.y - py)^2)
    px, py = tk.x, tk.y
  end
  local run_tps = MCP.agent_run_speed(c)

  return {
    ok = true,
    total_found = #tasks,
    planned_count = #ordered,
    est_walk_tiles = MCP.round(est_tiles, 1),
    est_walk_secs = MCP.est_walk_secs(est_tiles, run_tps),
    tasks = MCP.arr(ordered),
    skipped_missing_supplies = (#skipped > 0) and MCP.arr(skipped) or nil,
    skipped_bot_covered_repairs = (#skipped_bot_covered > 0) and MCP.arr(skipped_bot_covered) or nil,
    skipped_low_value_far_repairs = (#skipped_far_repairs > 0) and MCP.arr(skipped_far_repairs) or nil,
    bot_network_repair_gaps = (#bot_repair_gaps > 0) and MCP.arr(bot_repair_gaps) or nil,
    agent_position = MCP.P(c.position),
  }
end

-- ==================== EVENT PROBE (FOR ai_wait until_events=[...]) ====================
if action == "event_probe" then
  if c then surface = c.surface; force = c.force end
  local evs = {}
  local want = {}
  for _, nm in ipairs(args.events or {}) do
    local low = string.lower(tostring(nm))
    if low == "any_p0" then
      want.turret_empty = true
      want.entity_damaged = true
      want.power_brownout = true
      want.boiler_no_fuel = true
      want.no_power = true
    else
      want[low] = true
    end
  end

  local cr = force.current_research
  local res_name = cr and cr.name or nil
  local res_done_count = 0
  if want.research_done then
    for _, t in pairs(force.technologies) do if t.researched then res_done_count = res_done_count + 1 end end
  end

  if want.turret_empty then
    local turrets = surface.find_entities_filtered({ force = force, type = "ammo-turret" })
    local empty = {}
    for _, t in ipairs(turrets) do
      if t.valid and (not fair or MCP.can_see(surface, force, t)) then
        local cnt = 0
        pcall(function()
          local ti = t.get_inventory(defines.inventory.turret_ammo)
          if ti and ti.valid then for _, it in pairs(ti.get_contents()) do cnt = cnt + (it.count or 0) end end
        end)
        if cnt == 0 then
          empty[#empty + 1] = { unit_number = t.unit_number, position = MCP.P(t.position) }
          if #empty >= 4 then break end
        end
      end
    end
    if #empty > 0 then evs.turret_empty = { count = #empty, samples = MCP.arr(empty) } end
  end

  if want.entity_damaged then
    local ents = surface.find_entities_filtered({ force = force })
    local dmg = {}
    for _, e in ipairs(ents) do
      if e.valid and e.max_health and e.max_health > 0 and e.health < e.max_health * 0.85 and e.type ~= "character" then
        if not fair or MCP.can_see(surface, force, e) then
          dmg[#dmg + 1] = { unit_number = e.unit_number, name = e.name, position = MCP.P(e.position), health = MCP.round(e.health, 1) }
          if #dmg >= 4 then break end
        end
      end
    end
    if #dmg > 0 then evs.entity_damaged = { count = #dmg, samples = MCP.arr(dmg) } end
  end

  if want.boiler_no_fuel then
    local boilers = surface.find_entities_filtered({ force = force, type = "boiler" })
    local nf = {}
    for _, b in ipairs(boilers) do
      if b.valid and b.status == defines.entity_status.no_fuel then
        nf[#nf + 1] = { unit_number = b.unit_number, position = MCP.P(b.position) }
        if #nf >= 4 then break end
      end
    end
    if #nf > 0 then evs.boiler_no_fuel = { count = #nf, samples = MCP.arr(nf) } end
  end

  if want.no_power then
    local ms = surface.find_entities_filtered({ force = force, type = { "assembling-machine", "mining-drill", "lab", "inserter" } })
    local np = {}
    for _, m in ipairs(ms) do
      if m.valid and m.status == defines.entity_status.no_power then
        np[#np + 1] = { unit_number = m.unit_number, name = m.name, position = MCP.P(m.position) }
        if #np >= 4 then break end
      end
    end
    if #np > 0 then evs.no_power = { count = #np, samples = MCP.arr(np) } end
  end

  if want.power_brownout then
    pcall(function()
      local poles = surface.find_entities_filtered({ force = force, type = "electric-pole", limit = 120 })
      for _, p in ipairs(poles) do
        local sub = p.electric_network
        local pn = sub and sub.parent_network
        local fl = pn and pn.flow_last_tick
        if fl and fl.consumption_satisfaction and fl.consumption_satisfaction < 0.92 then
          evs.power_brownout = { satisfaction_pct = MCP.round(fl.consumption_satisfaction * 100, 1), position = MCP.P(p.position) }
          break
        end
      end
    end)
  end

  return {
    tick = game.tick,
    current_research = res_name,
    researched_count = res_done_count,
    events = evs,
  }
end

-- ==================== SELECTIVE BELT FLUSH PLAN & STEP (FOR ai_flush_belt) ====================
if action == "flush_plan" then
  if not c then MCP.err("AI Engineer '" .. tostring(agent_id) .. "' is not spawned yet. Call ai_spawn first.") end
  surface = c.surface
  force = c.force
  local max_belts = math.max(1, math.min(200, math.floor(tonumber(args.max_belts) or 64)))
  local lane_mode = string.lower(tostring(args.lane or "both"))
  local start_e = nil
  local bx = tonumber(args.x) or (type(args.position) == "table" and tonumber(args.position.x or args.position[1]) or nil)
  local by = tonumber(args.y) or (type(args.position) == "table" and tonumber(args.position.y or args.position[2]) or nil)
  local belt_types = { "transport-belt", "underground-belt", "splitter" }
  if args.unit_number then
    local un = tonumber(args.unit_number)
    if type(bx) == "number" and type(by) == "number" then
      for _, e in ipairs(surface.find_entities_filtered({ position = { bx, by }, radius = 2.0, force = force, type = belt_types })) do
        if e.valid and e.unit_number == un then start_e = e break end
      end
    end
    if not start_e then
      for _, e in ipairs(surface.find_entities_filtered({ position = c.position, radius = 32, force = force, type = belt_types })) do
        if e.valid and e.unit_number == un then start_e = e break end
      end
    end
    if not start_e then
      for _, e in ipairs(surface.find_entities_filtered({ force = force, type = belt_types })) do
        if e.valid and e.unit_number == un then start_e = e break end
      end
    end
  else
    if bx == nil or by == nil then MCP.err("ai_flush_belt requires unit_number or x, y (or position)") end
    local hits = surface.find_entities_filtered({ position = { bx, by }, radius = 1.5, force = force, type = belt_types })
    local best_d2 = math.huge
    for _, e in ipairs(hits) do
      if e.valid then
        local d2 = (e.position.x - bx)^2 + (e.position.y - by)^2
        if d2 < best_d2 then best_d2 = d2; start_e = e end
      end
    end
  end
  if not start_e or not start_e.valid then
    return { ok = false, reason = "belt_not_found" }
  end
  if fair and not MCP.can_see(surface, force, start_e) then
    return { ok = false, reason = "unexplored_fog_of_war" }
  end

  local remove_set, keep_set = nil, nil
  if type(args.remove_items) == "table" and #args.remove_items > 0 then
    remove_set = {}
    for _, it in ipairs(args.remove_items) do remove_set[tostring(it)] = true end
  end
  if type(args.keep_items) == "table" and #args.keep_items > 0 then
    keep_set = {}
    for _, it in ipairs(args.keep_items) do keep_set[tostring(it)] = true end
  end

  local function should_remove(iname)
    if remove_set then return remove_set[iname] == true end
    if keep_set then return keep_set[iname] ~= true end
    return true
  end

  local function lane_indices(e)
    if e.type == "splitter" then
      if lane_mode == "left" then return { 1, 3 }
      elseif lane_mode == "right" then return { 2, 4 }
      else return { 1, 2, 3, 4 } end
    else
      if lane_mode == "left" then return { 1 }
      elseif lane_mode == "right" then return { 2 }
      else return { 1, 2 } end
    end
  end

  -- BFS along connected belt segment (upstream + downstream + underground neighbours)
  local queue = { start_e }
  local visited = { [start_e.unit_number or 0] = true }
  local dirty = {}
  local scanned = 0
  local qi = 1
  while qi <= #queue and scanned < max_belts do
    local cur = queue[qi]
    qi = qi + 1
    if cur and cur.valid and (not fair or MCP.can_see(surface, force, cur)) then
      scanned = scanned + 1
      local bad_counts = {}
      local has_bad = false
      for _, li in ipairs(lane_indices(cur)) do
        pcall(function()
          local line = cur.get_transport_line(li)
          if line and line.valid then
            for _, it in pairs(line.get_contents() or {}) do
              if (it.count or 0) > 0 and should_remove(it.name) then
                bad_counts[it.name] = (bad_counts[it.name] or 0) + it.count
                has_bad = true
              end
            end
          end
        end)
      end
      if has_bad then
        dirty[#dirty + 1] = {
          unit_number = cur.unit_number,
          name = cur.name,
          x = MCP.round(cur.position.x, 2),
          y = MCP.round(cur.position.y, 2),
          items = bad_counts,
        }
      end
      -- Collect connected belt neighbours (belt_neighbours + underground neighbour)
      pcall(function()
        local bns = cur.belt_neighbours
        if bns then
          for _, list in pairs({ bns.inputs or {}, bns.outputs or {} }) do
            for _, nb in ipairs(list) do
              if nb and nb.valid and nb.force == force and nb.unit_number and not visited[nb.unit_number] then
                visited[nb.unit_number] = true
                queue[#queue + 1] = nb
              end
            end
          end
        end
        if cur.type == "underground-belt" then
          local unb = cur.underground_belt_neighbour
          if unb and unb.valid and unb.unit_number and not visited[unb.unit_number] then
            visited[unb.unit_number] = true
            queue[#queue + 1] = unb
          end
        end
      end)
    end
  end

  -- Nearest-neighbor TSP ordering of dirty belts
  local ordered = {}
  local used = {}
  local cur_x, cur_y = c.position.x, c.position.y
  local est_tiles = 0
  for _ = 1, #dirty do
    local best_i, best_d2 = nil, math.huge
    for i = 1, #dirty do
      if not used[i] then
        local d2 = (dirty[i].x - cur_x)^2 + (dirty[i].y - cur_y)^2
        if d2 < best_d2 then best_d2 = d2; best_i = i end
      end
    end
    if not best_i then break end
    used[best_i] = true
    local d = math.sqrt(best_d2)
    if d > 8.0 then est_tiles = est_tiles + (d - 7.0) end
    ordered[#ordered + 1] = dirty[best_i]
    cur_x, cur_y = dirty[best_i].x, dirty[best_i].y
  end

  local rd = 10
  pcall(function() rd = c.reach_distance end)
  return {
    ok = true,
    scanned_belts = scanned,
    dirty_belts_count = #ordered,
    targets = MCP.arr(ordered),
    agent_position = MCP.P(c.position),
    reach_distance = MCP.round(rd, 2),
    est_walk_tiles = MCP.round(est_tiles, 1),
    est_walk_secs = MCP.est_walk_secs(est_tiles, MCP.agent_run_speed(c)),
  }
end

if action == "flush_one" or action == "flush_batch" then
  if not c then MCP.err("AI Engineer '" .. tostring(agent_id) .. "' is not spawned yet. Call ai_spawn first.") end
  surface = c.surface
  force = c.force
  local belt_types = { "transport-belt", "underground-belt", "splitter" }

  local function find_belt_fast(un, hx, hy)
    if hx ~= nil and hy ~= nil then
      for _, e in ipairs(surface.find_entities_filtered({ position = { hx, hy }, radius = 1.5, force = force, type = belt_types })) do
        if e.valid and e.unit_number == un then return e end
      end
    end
    for _, e in ipairs(surface.find_entities_filtered({ position = c.position, radius = 32, force = force, type = belt_types })) do
      if e.valid and e.unit_number == un then return e end
    end
    for _, e in ipairs(surface.find_entities_filtered({ force = force, type = belt_types })) do
      if e.valid and e.unit_number == un then return e end
    end
    return nil
  end

  local remove_set, keep_set = nil, nil
  if type(args.remove_items) == "table" and #args.remove_items > 0 then
    remove_set = {}
    for _, it in ipairs(args.remove_items) do remove_set[tostring(it)] = true end
  end
  if type(args.keep_items) == "table" and #args.keep_items > 0 then
    keep_set = {}
    for _, it in ipairs(args.keep_items) do keep_set[tostring(it)] = true end
  end
  local function should_remove(iname)
    if remove_set then return remove_set[iname] == true end
    if keep_set then return keep_set[iname] ~= true end
    return true
  end

  local lane_mode = string.lower(tostring(args.lane or "both"))
  local rd = 10
  pcall(function() rd = c.reach_distance end)
  local ainv = c.get_main_inventory()

  local function flush_entity(target, taken_acc)
    local lidx = (target.type == "splitter")
      and ((lane_mode == "left" and { 1, 3 }) or (lane_mode == "right" and { 2, 4 }) or { 1, 2, 3, 4 })
      or ((lane_mode == "left" and { 1 }) or (lane_mode == "right" and { 2 }) or { 1, 2 })
    local any_taken = false
    local bp_full = false
    for _, li in ipairs(lidx) do
      pcall(function()
        local line = target.get_transport_line(li)
        if line and line.valid then
          for _, it in pairs(line.get_contents() or {}) do
            if (it.count or 0) > 0 and should_remove(it.name) then
              local q = it.quality or "normal"
              local ins = ainv.insert({ name = it.name, count = it.count, quality = q })
              if ins > 0 then
                line.remove_item({ name = it.name, count = ins, quality = q })
                taken_acc[it.name] = (taken_acc[it.name] or 0) + ins
                any_taken = true
              end
              if ins < it.count then bp_full = true end
            end
          end
        end
      end)
    end
    return any_taken, bp_full
  end

  if action == "flush_batch" then
    local req = args.targets
    if type(req) ~= "table" then MCP.err("flush_batch requires targets array") end
    local taken = {}
    local belts_cleaned = 0
    local backpack_full = false
    local out_of_reach = {}
    local max_r2 = (rd + 1.0) * (rd + 1.0)
    local cx, cy = c.position.x, c.position.y
    for _, item in ipairs(req) do
      local un = tonumber(item.unit_number)
      local hx = tonumber(item.x)
      local hy = tonumber(item.y)
      if un then
        if hx ~= nil and hy ~= nil and ((hx - cx)^2 + (hy - cy)^2) > max_r2 then
          out_of_reach[#out_of_reach + 1] = { unit_number = un, x = hx, y = hy }
        else
          local target = find_belt_fast(un, hx, hy)
          if target and target.valid then
            local d2 = (target.position.x - cx)^2 + (target.position.y - cy)^2
            if d2 > max_r2 then
              out_of_reach[#out_of_reach + 1] = {
                unit_number = target.unit_number,
                x = MCP.round(target.position.x, 2),
                y = MCP.round(target.position.y, 2),
              }
            else
              local did, full = flush_entity(target, taken)
              if did then belts_cleaned = belts_cleaned + 1 end
              if full then
                backpack_full = true
                break
              end
            end
          end
        end
      end
    end
    return {
      ok = true,
      belts_cleaned = belts_cleaned,
      taken = taken,
      backpack_full = backpack_full or nil,
      out_of_reach = MCP.arr(out_of_reach),
      agent_position = MCP.P(c.position),
      reach_distance = MCP.round(rd, 2),
    }
  end

  local un = tonumber(args.unit_number)
  if not un then MCP.err("flush_one requires unit_number") end
  local target = find_belt_fast(un, tonumber(args.x), tonumber(args.y))
  if not target or not target.valid then return { ok = false, reason = "belt_not_found" } end
  local dist = math.sqrt((target.position.x - c.position.x)^2 + (target.position.y - c.position.y)^2)
  if dist > rd + 1.0 then
    return { ok = false, reason = "out_of_reach", target_position = MCP.P(target.position), distance = MCP.round(dist, 2), reach_distance = MCP.round(rd, 2) }
  end
  local taken = {}
  local _, backpack_full = flush_entity(target, taken)
  return {
    ok = true,
    unit_number = target.unit_number,
    taken = taken,
    backpack_full = backpack_full or nil,
  }
end

MCP.err("unknown ai_sweeps action: " .. tostring(action))
