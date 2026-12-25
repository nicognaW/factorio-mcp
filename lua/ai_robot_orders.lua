-- ai_robot_orders: Fair-play construction-robot planner orders (`ai_order_deconstruct`, `ai_order_upgrade`)
-- and whole-blueprint pre-planner (`blueprint_plan` for `ai_build_blueprint`).
-- Strictly zero-cheat: NEVER destroys or upgrades entities instantly! Only issues native Factorio
-- Alt+D (`order_deconstruction`) and Alt+U (`order_upgrade`) planner orders executed by real bots.
local action = args.action
if type(action) ~= "string" or action == "" then MCP.err("ai_robot_orders action is required") end

local surface = MCP.surface(args)
local force = MCP.force(args)
local fair = args._fair_play == true

local function has_construction_coverage(pos)
  local covered = false
  local roboports = 0
  local bots = 0
  pcall(function()
    local ln = surface.find_logistic_network_by_position(pos, force)
    if ln and ln.valid then
      covered = true
      bots = ln.all_construction_robots or 0
      roboports = #(ln.cells or {})
    end
    -- Also check construction-radius (larger than logistic-radius) across ALL own-force networks so an
    -- overlapping 0-bot network never hides another network's active construction robots covering `pos`.
    if (not covered) or bots == 0 then
      for _, net in pairs(force.logistic_networks[surface.name] or {}) do
        if net and net.valid then
          local nbots = net.all_construction_robots or 0
          local ncells = #(net.cells or {})
          if (not covered) or nbots > bots then
            for _, cell in ipairs(net.cells or {}) do
              if cell and cell.valid and cell.is_in_construction_range(pos) then
                covered = true
                if nbots > bots or (nbots == bots and ncells > roboports) then
                  bots = nbots
                  roboports = ncells
                end
                break
              end
            end
          end
        end
      end
    end
  end)
  return covered, bots, roboports
end

local function check_area_bounds(area)
  local lt, rb = area[1], area[2]
  local w = math.abs(rb[1] - lt[1])
  local h = math.abs(rb[2] - lt[2])
  if w > 128 or h > 128 then
    MCP.err(string.format("area %.0fx%.0f too large (max 128x128 tiles per planner order)", w, h))
  end
  return { x = (lt[1] + rb[1]) * 0.5, y = (lt[2] + rb[2]) * 0.5 }, w, h
end

local function make_set(arr)
  if type(arr) ~= "table" or #arr == 0 then return nil end
  local s = {}
  for _, v in ipairs(arr) do s[tostring(v)] = true end
  return s
end

-- ==================== FAIR-PLAY DECONSTRUCTION PLANNER (ALT+D) ====================
if action == "deconstruct" then
  local cancel = (args.cancel == true)
  local limit = math.max(1, math.min(500, math.floor(tonumber(args.limit) or 200)))
  local name_set = make_set(args.names)
  local type_set = make_set(args.types)
  local exclude_set = make_set(args.exclude_names)
  local only_depleted = (args.only_depleted_drills == true)
  local only_dangling = (args.only_dangling_inserters == true)
  local trees_rocks_only = (args.trees_and_rocks_only == true)

  local candidates = {}
  local center_pos = nil
  local area = nil

  if type(args.unit_numbers) == "table" and #args.unit_numbers > 0 then
    local want = {}
    for _, un in ipairs(args.unit_numbers) do
      local n = tonumber(un)
      if n then want[n] = true end
    end
    for _, e in ipairs(surface.find_entities_filtered({ force = force })) do
      if e.valid and e.unit_number and want[e.unit_number] then
        candidates[#candidates + 1] = e
      end
    end
    if #candidates > 0 then center_pos = candidates[1].position end
  else
    local has_explicit_scope = (args.area ~= nil)
      or (args.left_top ~= nil and args.right_bottom ~= nil)
      or (args.position ~= nil)
      or (args.x ~= nil and args.y ~= nil)
    if not has_explicit_scope then
      MCP.err("ai_order_deconstruct requires an explicit target scope: provide `unit_numbers`, `area`, or `position` (`x`+`y`+`radius`). Empty/unscoped calls are rejected to prevent accidental mass deconstruction.")
    end
    local has_filter = (name_set ~= nil) or (type_set ~= nil) or only_depleted or only_dangling or trees_rocks_only
    if not cancel and not has_filter and args.confirm_all ~= true then
      MCP.err("ai_order_deconstruct without a filter (`names`, `types`, `only_depleted_drills`, `only_dangling_inserters`, or `trees_and_rocks_only`) requires `confirm_all=true` (or pass explicit `unit_numbers`) to prevent accidental area wipe.")
    end
    area = MCP.area(args, args.radius or 24)
    if not area then MCP.err("provide area, position+radius, or unit_numbers") end
    center_pos = check_area_bounds(area)
    if trees_rocks_only then
      candidates = surface.find_entities_filtered({ area = area, type = { "tree", "simple-entity", "cliff" } })
    elseif only_depleted then
      candidates = surface.find_entities_filtered({ area = area, force = force, type = "mining-drill" })
    elseif only_dangling then
      candidates = surface.find_entities_filtered({ area = area, force = force, type = "inserter" })
    else
      local flt = { area = area }
      if args.include_trees_and_rocks ~= true then
        flt.force = force
      end
      candidates = surface.find_entities_filtered(flt)
    end
  end

  local ordered = 0
  local already = 0
  local skipped = 0
  local by_name = {}
  local samples = {}

  for _, e in ipairs(candidates) do
    if ordered >= limit then break end
    if e.valid and e.type ~= "character" and e.type ~= "resource" and e.type ~= "corpse" and e.type ~= "item-entity" then
      local is_own = (e.force == force)
      local is_natural = (e.type == "tree" or e.type == "simple-entity" or e.type == "cliff")
      local allowed_force = is_own or (is_natural and (trees_rocks_only or args.include_trees_and_rocks == true))
      if allowed_force and (not fair or MCP.can_see(surface, force, e)) then
        local pass = true
        if name_set and not name_set[e.name] then pass = false end
        if pass and type_set and not type_set[e.type] then pass = false end
        if pass and exclude_set and exclude_set[e.name] then pass = false end
        if pass and only_depleted then
          pass = (e.status == defines.entity_status.no_minable_resources)
        end
        if pass and only_dangling then
          local info = MCP.inspect_inserter_targets(surface, force, e)
          pass = (info ~= nil and info.issue ~= nil)
        end
        if pass and e.valid then
          -- Capture entity metadata BEFORE order_deconstruction / cancel_deconstruction:
          -- in Factorio 2.x, calling `e.order_deconstruction(force)` on an `entity-ghost`
          -- or `tile-ghost` destroys the ghost immediately, invalidating `e`!
          local ename = e.name
          local eun = e.unit_number
          local epos = MCP.P(e.position)
          local is_decon = false
          pcall(function() if e.valid then is_decon = e.to_be_deconstructed() == true end end)
          if cancel then
            if is_decon then
              local ok_c = pcall(function() if e.valid then e.cancel_deconstruction(force) end end)
              if ok_c then
                ordered = ordered + 1
                by_name[ename] = (by_name[ename] or 0) + 1
                if #samples < 12 then
                  samples[#samples + 1] = { name = ename, unit_number = eun, position = epos }
                end
              else
                skipped = skipped + 1
              end
            else
              already = already + 1
            end
          else
            if is_decon then
              already = already + 1
            else
              local ok_o, res_o = pcall(function()
                if not e.valid then return false end
                return e.order_deconstruction(force)
              end)
              if ok_o and res_o ~= false then
                ordered = ordered + 1
                by_name[ename] = (by_name[ename] or 0) + 1
                if #samples < 12 then
                  samples[#samples + 1] = { name = ename, unit_number = eun, position = epos }
                end
              else
                skipped = skipped + 1
              end
            end
          end
        end
      end
    end
  end

  local covered, bots, rports = false, 0, 0
  if center_pos then covered, bots, rports = has_construction_coverage(center_pos) end

  if args._stream_fx and area and ordered > 0 then
    local label = cancel
      and string.format("[AI] 取消拆除标记 (%d)", ordered)
      or string.format("[AI] 红图标记拆除 (%d)", ordered)
    MCP.fx_area(surface, force, area, label, { r = 1.0, g = 0.35, b = 0.30, a = 0.92 }, 300)
  end

  local zero_bots_warn = (not cancel) and ordered > 0 and covered and (bots == 0)
  local decon_nudge = zero_bots_warn and string.format(
    "WARNING: Marked %d target(s) for deconstruction inside a %d-roboport network with 0 construction-robots! Nothing will be deconstructed until you insert construction-robot(s) into a roboport (call logistic_networks() / ai_fetch_items(items=['construction-robot']) + ai_transfer) or mine manually via ai_mine!",
    ordered, rports
  ) or nil

  return {
    ok = true,
    action = cancel and "cancel_deconstruct" or "order_deconstruct",
    ordered_count = ordered,
    already_in_state = already,
    skipped_count = skipped,
    by_name = by_name,
    samples = MCP.arr(samples),
    construction_coverage = {
      covered = covered,
      construction_robots = bots,
      roboport_cells = rports,
    },
    empty_roboport_warning = zero_bots_warn or nil,
    action_nudge = decon_nudge,
    note = cancel
      and "Cancelled deconstruction orders."
      or (zero_bots_warn and string.format("Marked for deconstruction (fair-play Alt+D), BUT roboport network (%d roboports) has 0 construction-robots — insert bots into a roboport or mine manually with ai_mine!", rports)
        or (covered and "Marked for construction robots (fair-play Alt+D; zero instant removal)."
          or "Marked for deconstruction (fair-play Alt+D). Note: area is currently outside construction roboport coverage; place a roboport + construction bots or mine manually with ai_mine.")),
  }
end

-- ==================== FAIR-PLAY UPGRADE PLANNER (ALT+U) ====================
if action == "upgrade" then
  local cancel = (args.cancel == true)
  local limit = math.max(1, math.min(500, math.floor(tonumber(args.limit) or 200)))
  local mapping = {}
  local raw_map = (type(args.mapping) == "table") and args.mapping
    or ((type(args.upgrade_map) == "table") and args.upgrade_map or nil)
    or ((type(args.upgrades) == "table") and args.upgrades or nil)
  if raw_map then
    for k, v in pairs(raw_map) do
      if type(k) == "string" and type(v) == "string" and k ~= "" and v ~= "" then
        mapping[k] = v
      end
    end
  end
  local from_name = args.from or args.from_entity or args.old or args.source
  local to_name = args.to or args.to_entity or args.new or args.target
  if type(from_name) == "string" and from_name ~= "" and type(to_name) == "string" and to_name ~= "" then
    mapping[from_name] = to_name
  end
  if not cancel and next(mapping) == nil then
    MCP.err("provide `from` + `to`, `mapping: {old: new}`, or `upgrade_map: {old: new}` (or cancel=true)")
  end

  -- Validate upgrade targets against live Factorio prototypes (strict fair play: real upgradeable prototypes only)
  if not cancel then
    for src, dst in pairs(mapping) do
      local sp = prototypes.entity[src]
      local dp = prototypes.entity[dst]
      if not sp then return { ok = false, reason = "unknown_source_entity", entity = src } end
      if not dp then return { ok = false, reason = "unknown_target_entity", entity = dst } end
      if sp.fast_replaceable_group ~= dp.fast_replaceable_group or not sp.fast_replaceable_group then
        return {
          ok = false,
          reason = "incompatible_upgrade_pair",
          from = src,
          to = dst,
          from_group = sp.fast_replaceable_group,
          to_group = dp.fast_replaceable_group,
        }
      end
    end
  end

  local candidates = {}
  local center_pos = nil
  local area = nil
  if type(args.unit_numbers) == "table" and #args.unit_numbers > 0 then
    local want = {}
    for _, un in ipairs(args.unit_numbers) do
      local n = tonumber(un)
      if n then want[n] = true end
    end
    for _, e in ipairs(surface.find_entities_filtered({ force = force })) do
      if e.valid and e.unit_number and want[e.unit_number] then
        candidates[#candidates + 1] = e
      end
    end
    if #candidates > 0 then center_pos = candidates[1].position end
  else
    area = MCP.area(args, args.radius or 32)
    if not area then MCP.err("provide area, position+radius, or unit_numbers") end
    center_pos = check_area_bounds(area)
    local names = {}
    for src, _ in pairs(mapping) do names[#names + 1] = src end
    local flt = { area = area, force = force }
    if not cancel and #names > 0 then flt.name = names end
    candidates = surface.find_entities_filtered(flt)
  end

  local ordered = 0
  local already = 0
  local skipped = 0
  local by_pair = {}
  local samples = {}

  for _, e in ipairs(candidates) do
    if ordered >= limit then break end
    if e.valid and e.force == force and (not fair or MCP.can_see(surface, force, e)) then
      local ename = e.name
      local eun = e.unit_number
      local epos = MCP.P(e.position)
      local is_up = false
      pcall(function() if e.valid then is_up = e.to_be_upgraded() == true end end)
      if cancel then
        if is_up then
          local ok_c = pcall(function() if e.valid then e.cancel_upgrade(force) end end)
          if ok_c then
            ordered = ordered + 1
            if #samples < 12 then
              samples[#samples + 1] = { name = ename, unit_number = eun, position = epos }
            end
          else
            skipped = skipped + 1
          end
        else
          already = already + 1
        end
      else
        local dst = mapping[ename]
        if dst and dst ~= ename then
          local cur_tgt = nil
          if is_up then
            pcall(function() if e.valid then local t = e.get_upgrade_target() if t then cur_tgt = t.name end end end)
          end
          if cur_tgt == dst then
            already = already + 1
          else
            local ok_u, res_u = pcall(function()
              if not e.valid then return false end
              return e.order_upgrade({ force = force, target = dst })
            end)
            if ok_u and res_u ~= false then
              ordered = ordered + 1
              local pk = ename .. " -> " .. dst
              by_pair[pk] = (by_pair[pk] or 0) + 1
              if #samples < 12 then
                samples[#samples + 1] = {
                  from = ename,
                  to = dst,
                  unit_number = eun,
                  position = epos,
                }
              end
            else
              skipped = skipped + 1
            end
          end
        end
      end
    end
  end

  local covered, bots, rports = false, 0, 0
  if center_pos then covered, bots, rports = has_construction_coverage(center_pos) end

  if args._stream_fx and area and ordered > 0 then
    local label = cancel
      and string.format("[AI] 取消升级标记 (%d)", ordered)
      or string.format("[AI] 绿图标记升级 (%d)", ordered)
    MCP.fx_area(surface, force, area, label, { r = 0.30, g = 0.96, b = 0.55, a = 0.92 }, 300)
  end

  local zero_bots_warn = (not cancel) and ordered > 0 and covered and (bots == 0)
  local up_nudge = zero_bots_warn and string.format(
    "WARNING: Marked %d target(s) for upgrade inside a %d-roboport network with 0 construction-robots! Upgrades will sit pending until you insert construction-robot(s) into a roboport via ai_transfer or upgrade in-place via ai_place(replace_existing=true)!",
    ordered, rports
  ) or nil

  return {
    ok = true,
    action = cancel and "cancel_upgrade" or "order_upgrade",
    ordered_count = ordered,
    already_in_state = already,
    skipped_count = skipped,
    by_upgrade = by_pair,
    samples = MCP.arr(samples),
    construction_coverage = {
      covered = covered,
      construction_robots = bots,
      roboport_cells = rports,
    },
    empty_roboport_warning = zero_bots_warn or nil,
    action_nudge = up_nudge,
    note = cancel
      and "Cancelled upgrade orders."
      or (zero_bots_warn and string.format("Marked for upgrade (fair-play Alt+U), BUT roboport network (%d roboports) has 0 construction-robots — insert bots into a roboport or upgrade in-place with ai_place(replace_existing=true)!", rports)
        or (covered and "Marked for construction robot upgrade (fair-play Alt+U; requires real replacement items in logistic storage)."
          or "Marked for upgrade (fair-play Alt+U). Note: area is outside construction roboport coverage; place a roboport + construction bots + items in storage chests, or upgrade in-place with ai_place(replace_existing=true).")),
  }
end

-- ==================== BLUEPRINT PRE-PLANNER (FOR ai_build_blueprint) ====================
if action == "blueprint_plan" then
  local agent_id = args.agent_id or "ai"
  local agents = storage and storage.__factorio_mcp_agents
  local rec = agents and agents[agent_id]
  local c = rec and rec.entity and rec.entity.valid and rec.entity or nil
  local start_x = c and c.position.x or 0
  local start_y = c and c.position.y or 0
  local ents = args.entities
  if type(ents) ~= "table" or #ents == 0 then MCP.err("blueprint_plan requires non-empty entities array") end

  -- Bounding box & construction robot coverage check
  local minx, miny, maxx, maxy = math.huge, math.huge, -math.huge, -math.huge
  for _, e in ipairs(ents) do
    local x, y = tonumber(e.x), tonumber(e.y)
    if x and y then
      if x < minx then minx = x end
      if y < miny then miny = y end
      if x > maxx then maxx = x end
      if y > maxy then maxy = y end
    end
  end
  local cx, cy = (minx + maxx) * 0.5, (miny + maxy) * 0.5
  if fair and not MCP.is_charted(surface, force, cx, cy) then
    return { ok = false, reason = "unexplored_fog_of_war", center = { x = MCP.round(cx, 2), y = MCP.round(cy, 2) } }
  end
  local covered, bots, rports = has_construction_coverage({ x = cx, y = cy })
  local corners_covered = covered
  if covered then
    local c1 = has_construction_coverage({ x = minx, y = miny })
    local c2 = has_construction_coverage({ x = maxx, y = maxy })
    corners_covered = c1 and c2
  end

  -- Pre-filter already-built identical entities, count already-ghosted entities (for ghost mode),
  -- detect natural mineable trees/rocks in `obstacles`, and record non-mineable blockers in `blocking_entities`.
  local pending = {}
  local already_built = 0
  local already_ghosted = 0
  local bom = {}
  local obstacles = {}
  local blocking_entities = {}
  local seen_obs = {}
  local seen_blk = {}

  for _, e in ipairs(ents) do
    local name = e.name
    local x, y = tonumber(e.x), tonumber(e.y)
    local proto = name and prototypes.entity[name] or nil
    if proto and x and y then
      local dir = defines.direction.north
      if type(e.direction) == "number" then dir = math.floor(e.direction) % 16
      elseif type(e.direction) == "string" then
        local d = defines.direction[string.lower(e.direction)]
        if d ~= nil then dir = d end
      end
      local is_done = false
      local is_ghost_done = false
      local want_btg = e.belt_to_ground_type or e.type
      local want_recipe = (type(e.recipe) == "string" and e.recipe ~= "") and e.recipe or nil
      local has_explicit_dir = (e.direction ~= nil)
      local hits = surface.find_entities_filtered({ position = { x, y }, radius = 1.6 })
      for _, ex in ipairs(hits) do
        if ex.valid then
          if ex.force == force and ex.name == name and math.abs(ex.position.x - x) < 0.35 and math.abs(ex.position.y - y) < 0.35 then
            local has_fluidbox = false
            pcall(function() has_fluidbox = (ex.fluidbox and #ex.fluidbox > 0) end)
            local dir_ok = (not ex.supports_direction)
              or ex.direction == dir
              or proto.type == "furnace"
              or proto.type == "electric-pole"
              or proto.type == "container"
              or (proto.type == "assembling-machine" and (not has_explicit_dir or not has_fluidbox))
            local btg_ok = true
            if ex.type == "underground-belt" then
              local cur_btg = nil
              pcall(function() cur_btg = ex.belt_to_ground_type end)
              local exp_btg = (want_btg == "output") and "output" or "input"
              btg_ok = (cur_btg == exp_btg)
            end
            local rec_ok = true
            if want_recipe and (ex.type == "assembling-machine" or ex.type == "furnace") then
              local cur_rec = nil
              pcall(function() local r = ex.get_recipe() if r then cur_rec = r.name end end)
              rec_ok = (cur_rec == want_recipe)
            end
            if dir_ok and btg_ok and rec_ok then
              is_done = true
              break
            end
          elseif ex.force == force and ex.type == "entity-ghost" and ex.ghost_name == name and math.abs(ex.position.x - x) < 0.55 and math.abs(ex.position.y - y) < 0.55 then
            local dir_ok = (not proto.supports_direction)
              or ex.direction == dir
              or proto.type == "furnace"
              or proto.type == "electric-pole"
              or proto.type == "container"
              or proto.type == "assembling-machine"
            local btg_ok = true
            if ex.ghost_type == "underground-belt" then
              local cur_btg = nil
              pcall(function() cur_btg = ex.belt_to_ground_type end)
              local exp_btg = (want_btg == "output") and "output" or "input"
              btg_ok = (cur_btg == exp_btg)
            end
            if dir_ok and btg_ok then
              is_ghost_done = true
            end
          elseif (ex.type == "tree" or ex.type == "simple-entity") and math.abs(ex.position.x - x) < 1.3 and math.abs(ex.position.y - y) < 1.3 then
            local ok_m = ex.prototype and ex.prototype.mineable_properties and ex.prototype.mineable_properties.minable
            if ok_m then
              local okey = string.format("%.1f:%.1f", ex.position.x, ex.position.y)
              if not seen_obs[okey] then
                seen_obs[okey] = true
                obstacles[#obstacles + 1] = { name = ex.name, type = ex.type, x = MCP.round(ex.position.x, 2), y = MCP.round(ex.position.y, 2) }
              end
            end
          elseif ex.type == "cliff" and math.abs(ex.position.x - x) < 1.5 and math.abs(ex.position.y - y) < 1.5 then
            local bkey = string.format("cliff:%.1f:%.1f", ex.position.x, ex.position.y)
            if not seen_blk[bkey] then
              seen_blk[bkey] = true
              blocking_entities[#blocking_entities + 1] = { name = ex.name, type = "cliff", x = MCP.round(ex.position.x, 2), y = MCP.round(ex.position.y, 2) }
            end
          end
        end
      end
      if is_done then
        already_built = already_built + 1
      else
        if is_ghost_done then
          already_ghosted = already_ghosted + 1
        else
          -- Diagnostic-only blocker scan (NEVER added to mineable `obstacles` so hand clear_obstacles never mines buildings!)
          pcall(function()
            if not surface.can_place_entity({ name = name, position = { x, y }, direction = dir, force = force }) then
              local tile = surface.get_tile(math.floor(x), math.floor(y))
              if tile and tile.valid and tile.collides_with and tile.collides_with("player") then
                local bkey = string.format("tile:%.1f:%.1f", math.floor(x), math.floor(y))
                if not seen_blk[bkey] then
                  seen_blk[bkey] = true
                  blocking_entities[#blocking_entities + 1] = { name = tile.name, type = "unbuildable-tile", x = MCP.round(x, 2), y = MCP.round(y, 2) }
                end
              else
                local bb = proto.collision_box
                local ltx, lty = bb and bb.left_top.x or -0.45, bb and bb.left_top.y or -0.45
                local rbx, rby = bb and bb.right_bottom.x or 0.45, bb and bb.right_bottom.y or 0.45
                if dir == defines.direction.east then
                  ltx, lty, rbx, rby = -rby, ltx, -lty, rbx
                elseif dir == defines.direction.south then
                  ltx, lty, rbx, rby = -rbx, -rby, -ltx, -lty
                elseif dir == defines.direction.west then
                  ltx, lty, rbx, rby = lty, -rbx, rby, -ltx
                end
                local blk_hits = surface.find_entities_filtered({
                  area = { { x + ltx + 0.05, y + lty + 0.05 }, { x + rbx - 0.05, y + rby - 0.05 } },
                })
                for _, ex in ipairs(blk_hits) do
                  if ex.valid and ex.type ~= "character" and ex.type ~= "resource" and ex.type ~= "corpse" and ex.type ~= "item-entity" and ex.type ~= "tree" and ex.type ~= "simple-entity" and ex.type ~= "entity-ghost" then
                    local bkey = string.format("ent:%.1f:%.1f", ex.position.x, ex.position.y)
                    if not seen_blk[bkey] then
                      seen_blk[bkey] = true
                      blocking_entities[#blocking_entities + 1] = { name = ex.name, type = ex.type, x = MCP.round(ex.position.x, 2), y = MCP.round(ex.position.y, 2) }
                    end
                    break
                  end
                end
              end
            end
          end)
        end
        pending[#pending + 1] = e
        local reqs = proto.items_to_place_this
        if reqs and reqs[1] then
          local iname = reqs[1].name
          bom[iname] = (bom[iname] or 0) + (reqs[1].count or 1)
        end
      end
    end
  end

  -- Nearest-neighbor TSP ordering from AI Engineer's position (drastically reduces walk zig-zag!)
  local ordered = {}
  local used = {}
  local cur_x, cur_y = start_x, start_y
  for _ = 1, #pending do
    local best_i, best_d2 = nil, math.huge
    for i = 1, #pending do
      if not used[i] then
        local dx = (tonumber(pending[i].x) or 0) - cur_x
        local dy = (tonumber(pending[i].y) or 0) - cur_y
        local d2 = dx * dx + dy * dy
        if d2 < best_d2 then best_d2 = d2; best_i = i end
      end
    end
    if not best_i then break end
    used[best_i] = true
    ordered[#ordered + 1] = pending[best_i]
    cur_x = tonumber(pending[best_i].x) or cur_x
    cur_y = tonumber(pending[best_i].y) or cur_y
  end

  -- Compare BOM against AI backpack
  local missing = {}
  if c then
    local ainv = c.get_main_inventory()
    if ainv and ainv.valid then
      for iname, need in pairs(bom) do
        local have = ainv.get_item_count(iname)
        if have < need then
          missing[iname] = need - have
        end
      end
    end
  end

  local est_tiles = 0
  local px, py = start_x, start_y
  for _, ent in ipairs(ordered) do
    local ex, ey = tonumber(ent.x) or px, tonumber(ent.y) or py
    local d = math.sqrt((ex - px)^2 + (ey - py)^2)
    if d > 6.0 then
      est_tiles = est_tiles + (d - 5.0)
      px, py = ex, ey
    end
  end
  local run_tps = MCP.agent_run_speed(c)

  return {
    ok = true,
    total_requested = #ents,
    already_built = already_built,
    already_ghosted = already_ghosted,
    pending_count = #ordered,
    est_walk_tiles = MCP.round(est_tiles, 1),
    est_walk_secs = MCP.est_walk_secs(est_tiles, run_tps),
    ordered_entities = MCP.arr(ordered),
    obstacles = MCP.arr(obstacles),
    blocking_entities = (#blocking_entities > 0) and MCP.arr(blocking_entities) or nil,
    bom = bom,
    missing_from_backpack = missing,
    construction_coverage = {
      covered = corners_covered,
      center_covered = covered,
      construction_robots = bots,
      roboport_cells = rports,
    },
    center = { x = MCP.round(cx, 2), y = MCP.round(cy, 2) },
  }
end

MCP.err("unknown ai_robot_orders action: " .. tostring(action))
