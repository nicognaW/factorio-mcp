-- find_build_site: Fair-play geometric placement solver on charted chunks only.
-- Modes:
--   "area"          : nearest clear WxH buildable rectangle (optionally listing trees to clear)
--   "offshore_pump" : exact valid shoreline {x, y, direction} + boiler/steam-engine layout check
--   "mining_drill"  : non-overlapping drill sites on a charted ore patch + exact drop_position
--   "check"         : dry-run batch check returning per-entity ok / blocked_by / nearest_free_position
local surface = MCP.surface(args)
local force = MCP.force(args)
local fair = args._fair_play == true
local mode = args.mode or "area"

local ref_x, ref_y = 0, 0
if args.position then
  ref_x = tonumber(args.position.x or args.position[1]) or 0
  ref_y = tonumber(args.position.y or args.position[2]) or 0
elseif args.x ~= nil and args.y ~= nil then
  ref_x = tonumber(args.x) or 0
  ref_y = tonumber(args.y) or 0
else
  local agents = storage and storage.__factorio_mcp_agents
  local rec = agents and agents[args.agent_id or "ai"]
  if rec and rec.entity and rec.entity.valid then
    ref_x, ref_y = rec.entity.position.x, rec.entity.position.y
  else
    local pl = MCP.player(args, true)
    if pl and pl.valid then ref_x, ref_y = pl.position.x, pl.position.y end
  end
end

local function parse_dir(d)
  if d == nil then return defines.direction.north end
  if type(d) == "number" then return math.floor(d) % 16 end
  if type(d) == "string" then
    local v = defines.direction[string.lower(d)]
    if v ~= nil then return v end
  end
  return defines.direction.north
end

local function charted_box(x1, y1, x2, y2)
  if not fair then return true end
  return MCP.is_charted(surface, force, x1, y1)
    and MCP.is_charted(surface, force, x2, y1)
    and MCP.is_charted(surface, force, x1, y2)
    and MCP.is_charted(surface, force, x2, y2)
    and MCP.is_charted(surface, force, (x1 + x2) * 0.5, (y1 + y2) * 0.5)
end

-- ==================== MODE: CHECK (DRY-RUN BATCH VALIDATOR) ====================
if mode == "check" then
  local ents = args.entities
  if type(ents) ~= "table" or #ents == 0 then MCP.err("mode='check' requires entities array") end
  local results = {}
  local ok_count = 0
  local natural_obstacle_conflicts = 0
  local own_building_conflicts = 0
  local pole_checks = {}
  local ug_pipe_checks = {}
  local RAIL_TRACK_TYPES = {
    ["straight-rail"] = true, ["half-diagonal-rail"] = true,
    ["curved-rail-a"] = true, ["curved-rail-b"] = true,
    ["legacy-straight-rail"] = true, ["legacy-curved-rail"] = true,
    ["elevated-straight-rail"] = true, ["elevated-half-diagonal-rail"] = true,
    ["elevated-curved-rail-a"] = true, ["elevated-curved-rail-b"] = true,
    ["rail-ramp"] = true, ["rail-support"] = true,
  }
  local RAIL_ATTACHED_TYPES = {
    ["train-stop"] = true, ["rail-signal"] = true, ["rail-chain-signal"] = true,
    ["locomotive"] = true, ["cargo-wagon"] = true, ["fluid-wagon"] = true, ["artillery-wagon"] = true,
  }
  local planned_rails = {}
  for _, ent in ipairs(ents) do
    local p = ent.name and prototypes.entity[ent.name]
    local px, py = tonumber(ent.x), tonumber(ent.y)
    if p and px and py and RAIL_TRACK_TYPES[p.type] then
      planned_rails[#planned_rails + 1] = { x = px, y = py, name = ent.name }
    end
  end
  local function has_planned_rail_near(x, y, max_d)
    local d2 = max_d * max_d
    for _, pr in ipairs(planned_rails) do
      local dx, dy = pr.x - x, pr.y - y
      if (dx * dx + dy * dy) <= d2 then return true end
    end
    return false
  end
  local function classify_blocker(e)
    local et = e.type
    if et == "tree" or et == "simple-entity" or et == "cliff" then
      return "natural_obstacle"
    elseif et == "entity-ghost" or et == "tile-ghost" then
      return "ghost"
    elseif e.force == force then
      return "own_building"
    else
      local is_en = false
      pcall(function() is_en = (e.force ~= nil and e.force.is_enemy(force)) end)
      if is_en then return "enemy" end
      return "other"
    end
  end
  for idx, ent in ipairs(ents) do
    local name = ent.name
    local x, y = tonumber(ent.x), tonumber(ent.y)
    local dir = parse_dir(ent.direction)
    local proto = name and prototypes.entity[name]
    if not proto or x == nil or y == nil then
      results[#results + 1] = { index = idx - 1, ok = false, reason = "invalid_entity_or_coords", name = name }
    elseif fair and not MCP.is_charted(surface, force, x, y) then
      results[#results + 1] = { index = idx - 1, ok = false, reason = "unexplored_fog_of_war", name = name, position = { x = x, y = y } }
    else
      local can_m = surface.can_place_entity({ name = name, position = { x, y }, direction = dir, force = force, build_check_type = defines.build_check_type.manual })
      local can_s = surface.can_place_entity({ name = name, position = { x, y }, direction = dir, force = force, build_check_type = defines.build_check_type.script })
      if can_m and can_s then
        ok_count = ok_count + 1
        local entry = { index = idx - 1, ok = true, name = name, position = { x = x, y = y }, direction = MCP.dir(dir) }
        local bgs = nil
        pcall(function() bgs = proto.build_grid_size end)
        if bgs == 2 and (RAIL_TRACK_TYPES[proto.type] or proto.type == "train-stop") then
          entry.build_grid_size = 2
          entry.rail_grid_aligned = (math.abs(x - math.floor(x + 0.5)) < 0.05) and (math.abs(y - math.floor(y + 0.5)) < 0.05)
        end
        -- For mining drills, also verify actual charted ore coverage under the drill's mining radius!
        if proto.type == "mining-drill" then
          local mrad = 0.99
          pcall(function()
            local r = proto.get_mining_drill_radius()
            if type(r) == "number" and r > 0 then mrad = r end
          end)
          local ores = surface.find_entities_filtered({
            area = { { x - mrad, y - mrad }, { x + mrad, y + mrad } },
            type = "resource",
          })
          local by_ore = {}
          local ore_types = 0
          local total_tiles = 0
          for _, oe in ipairs(ores) do
            if not fair or MCP.is_charted(surface, force, oe.position.x, oe.position.y) then
              if not by_ore[oe.name] then ore_types = ore_types + 1 end
              by_ore[oe.name] = (by_ore[oe.name] or 0) + 1
              total_tiles = total_tiles + 1
            end
          end
          entry.has_ore = total_tiles > 0
          entry.covered_tiles = total_tiles
          entry.covered_resources = by_ore
          entry.is_mixed_ore = ore_types > 1
          if total_tiles == 0 then
            entry.warning = "no_resource_under_drill"
          elseif ore_types > 1 then
            entry.warning = "mixed_ore_under_drill"
          end
        elseif proto.type == "electric-pole" then
          local reach = 7.5
          pcall(function()
            local r = proto.get_max_wire_distance(ent.quality)
            if type(r) == "number" and r > 0 then reach = r end
          end)
          entry.max_wire_distance = MCP.round(reach, 2)
          pole_checks[#pole_checks + 1] = { entry = entry, name = name, x = x, y = y, reach = reach }
        elseif proto.type == "pipe-to-ground" then
          local max_dist, base_norm, base_ug = MCP.underground_pipe_proto_info(proto)
          local surf_dir = (dir + base_norm) % 16
          local ug_dir = (dir + base_ug) % 16
          entry.surface_direction = MCP.dir(surf_dir)
          entry.underground_direction = MCP.dir(ug_dir)
          entry.max_underground_distance = max_dist
          ug_pipe_checks[#ug_pipe_checks + 1] = {
            entry = entry,
            name = name,
            x = x,
            y = y,
            dir = dir,
            surf_dir = surf_dir,
            ug_dir = ug_dir,
            max_dist = max_dist,
          }
        end
        results[#results + 1] = entry
      else
        local blocked_by = {}
        local saw_natural, saw_own = false, false
        pcall(function()
          local bb = proto.collision_box
          local rx = bb and math.max(1.0, (bb.right_bottom.x - bb.left_top.x) * 0.6) or 1.0
          local ry = bb and math.max(1.0, (bb.right_bottom.y - bb.left_top.y) * 0.6) or 1.0
          for _, e in pairs(surface.find_entities_filtered({ area = { { x - rx, y - ry }, { x + rx, y + ry } } })) do
            if e.valid and e.type ~= "resource" and e.type ~= "fish" and e.type ~= "corpse" and e.type ~= "item-entity" and (not fair or MCP.can_see(surface, force, e)) then
              local kind = classify_blocker(e)
              if kind == "natural_obstacle" then saw_natural = true
              elseif kind == "own_building" then saw_own = true end
              if #blocked_by < 5 then
                blocked_by[#blocked_by + 1] = {
                  name = e.name,
                  type = e.type,
                  force = e.force and e.force.name or nil,
                  blocker_kind = kind,
                  unit_number = e.unit_number,
                  position = MCP.P(e.position),
                }
              end
            end
          end
        end)
        if saw_natural then natural_obstacle_conflicts = natural_obstacle_conflicts + 1 end
        if saw_own then own_building_conflicts = own_building_conflicts + 1 end
        local nf = nil
        pcall(function()
          local p = surface.find_non_colliding_position(name, { x, y }, 10, 0.5)
          if p and (not fair or MCP.is_charted(surface, force, p.x, p.y)) then nf = MCP.P(p) end
        end)
        local tile_diag = MCP.diagnose_placement_failure(surface, force, proto, x, y, dir, blocked_by, fair)
        if not nf and tile_diag and tile_diag.valid_shore_candidates and type(tile_diag.valid_shore_candidates) == "table" and tile_diag.valid_shore_candidates[1] then
          nf = tile_diag.valid_shore_candidates[1].position
        end
        local is_rail_attached = RAIL_ATTACHED_TYPES[proto.type] == true
        local is_rolling = (proto.type == "locomotive" or proto.type == "cargo-wagon" or proto.type == "fluid-wagon" or proto.type == "artillery-wagon")
        local tile_ok = (tile_diag == nil or (tile_diag.failure_detail ~= "water_tile_not_buildable" and tile_diag.failure_detail ~= "void_tile_not_buildable"))
        local has_solid_blocker = false
        for _, blk in ipairs(blocked_by) do
          if blk.type ~= "character" then has_solid_blocker = true; break end
        end
        local req_rail = false
        local planned_rail_near = false
        if is_rail_attached and (not has_solid_blocker) and tile_ok and (can_s == true or is_rolling) then
          req_rail = true
          planned_rail_near = has_planned_rail_near(x, y, is_rolling and 4.0 or 3.0)
        end
        local fail_detail = (tile_diag and tile_diag.failure_detail) or (req_rail and "requires_rail_first") or nil
        local fail_hint = (tile_diag and tile_diag.hint) or nil
        if req_rail then
          fail_hint = planned_rail_near
            and string.format("Tile is clear; %s requires the planned rail to be placed first (place rails before stops/signals/rolling stock in ai_place).", name)
            or string.format("Tile is clear; %s requires an adjacent/underlying rail first (rails snap to the 2-tile grid; stops & signals attach on the RIGHT-hand side of travel).", name)
        end
        results[#results + 1] = {
          index = idx - 1,
          ok = false,
          reason = "placement_blocked",
          failure_detail = fail_detail,
          requires_rail_first = req_rail or nil,
          planned_rail_in_batch = req_rail and planned_rail_near or nil,
          can_place_once_rail_exists = req_rail and true or nil,
          tile = tile_diag and tile_diag.tile or nil,
          name = name,
          position = { x = x, y = y },
          blocked_by = (#blocked_by > 0) and MCP.arr(blocked_by) or nil,
          valid_shore_candidates = tile_diag and tile_diag.valid_shore_candidates or nil,
          hint = fail_hint,
          nearest_free_position = nf,
        }
      end
    end
  end
  -- Validate electric-pole wire connectivity across existing charted poles & batch chains
  local isolated_pole_warnings = 0
  if #pole_checks > 0 then
    pcall(function()
      local gen_nets = {}
      local gens = surface.find_entities_filtered({
        force = force,
        type = { "generator", "solar-panel", "accumulator", "fusion-generator", "electric-energy-interface" },
      })
      -- Factorio 2.1: keep 1-based electric_network_id and 0-based LuaElectricSubNetwork.id separate!
      local gen_sub_nets = {}
      for _, g in ipairs(gens) do
        if g.valid and g.electric_network_id then
          gen_nets[g.electric_network_id] = true
          pcall(function()
            local sub = g.electric_network
            if sub and sub.id ~= nil then gen_sub_nets[sub.id] = true end
            if sub and sub.parent_network then
              for _, sn in pairs(sub.parent_network.sub_networks or {}) do
                if sn.id ~= nil then gen_sub_nets[sn.id] = true end
              end
            end
          end)
        end
      end
      local net_powered_cache = {}
      local function pole_is_powered(pe)
        local nid = pe.electric_network_id
        if nid == nil then return false end
        if net_powered_cache[nid] ~= nil then return net_powered_cache[nid] end
        local powered = gen_nets[nid] == true
        if not powered then
          pcall(function()
            local sub = pe.electric_network
            if sub and sub.id ~= nil and gen_sub_nets[sub.id] then
              powered = true
            end
            local pnet = sub and sub.parent_network
            if not powered and pnet then
              if pnet.flow_last_tick and (pnet.flow_last_tick.consumption_satisfaction or 0) > 0 then
                powered = true
              end
              if not powered and pnet.sub_networks then
                for _, sn in pairs(pnet.sub_networks) do
                  if sn.id ~= nil and gen_sub_nets[sn.id] then powered = true; break end
                end
              end
            end
            if not powered then
              local st = (pnet and pnet.statistics) or pe.electric_network_statistics
              if st then
                for pname in pairs(st.output_counts or {}) do
                  if (st.get_flow_count({ name = pname, category = "output", precision_index = defines.flow_precision_index.five_seconds }) or 0) > 0 then
                    powered = true; break
                  end
                end
              end
            end
          end)
        end
        net_powered_cache[nid] = powered
        return powered
      end
      local existing_poles = {}
      local any_powered_existing = false
      local copper_cid = defines.wire_connector_id and defines.wire_connector_id.pole_copper
      for _, pe in ipairs(surface.find_entities_filtered({ force = force, type = "electric-pole" })) do
        if pe.valid and (not fair or MCP.is_charted(surface, force, pe.position.x, pe.position.y)) then
          local pre = 7.5
          pcall(function()
            local r = pe.prototype.get_max_wire_distance(pe.quality)
            if type(r) == "number" and r > 0 then pre = r end
          end)
          local cc = 0
          if copper_cid then
            pcall(function()
              local wc = pe.get_wire_connector(copper_cid, false)
              if wc and wc.connection_count then cc = wc.connection_count end
            end)
          end
          local hp = pole_is_powered(pe)
          if hp then any_powered_existing = true end
          existing_poles[#existing_poles + 1] = {
            name = pe.name,
            x = pe.position.x,
            y = pe.position.y,
            reach = pre,
            network_id = pe.electric_network_id,
            has_power = hp,
            conn_count = cc,
            can_connect = cc < 5,
          }
        end
      end
      local queue = {}
      for i, pc in ipairs(pole_checks) do
        local ex_conn = 0
        local ex_powered = false
        local ex_full_conn = 0
        for _, ep in ipairs(existing_poles) do
          local dx, dy = pc.x - ep.x, pc.y - ep.y
          local eff = math.min(pc.reach, ep.reach)
          if (dx * dx + dy * dy) <= (eff * eff + 1e-4) then
            if ep.can_connect then
              ex_conn = ex_conn + 1
              if ep.has_power then ex_powered = true end
            elseif ep.has_power then
              ex_full_conn = ex_full_conn + 1
            end
          end
        end
        pc.ex_conn = ex_conn
        pc.ex_full_conn = ex_full_conn
        pc.powered = ex_powered
        if ex_powered then queue[#queue + 1] = i end
      end
      -- Propagate power through chained poles inside the same check batch
      local head = 1
      while head <= #queue do
        local ci = queue[head]; head = head + 1
        local a = pole_checks[ci]
        for j, b in ipairs(pole_checks) do
          if not b.powered then
            local dx, dy = a.x - b.x, a.y - b.y
            local eff = math.min(a.reach, b.reach)
            if (dx * dx + dy * dy) <= (eff * eff + 1e-4) then
              b.powered = true
              queue[#queue + 1] = j
            end
          end
        end
      end
      for _, pc in ipairs(pole_checks) do
        local e = pc.entry
        e.connects_to_existing_poles = pc.ex_conn
        e.connects_to_powered_grid = pc.powered
        if not pc.powered and any_powered_existing then
          isolated_pole_warnings = isolated_pole_warnings + 1
          e.warning = "isolated_pole_island"
          local best, best_d2 = nil, 1e18
          for _, ep in ipairs(existing_poles) do
            if ep.has_power then
              local dx, dy = pc.x - ep.x, pc.y - ep.y
              local d2 = dx * dx + dy * dy
              local better = false
              if not best then
                better = true
              elseif ep.can_connect and not best.can_connect and d2 <= (best_d2 * 1.5 + 16) then
                better = true
              elseif (ep.can_connect == best.can_connect) and d2 < best_d2 then
                better = true
              end
              if better then best = ep; best_d2 = d2 end
            end
          end
          if best then
            local dist = math.sqrt(best_d2)
            local eff = math.min(pc.reach, best.reach)
            e.nearest_powered_pole = {
              name = best.name,
              position = { x = MCP.round(best.x, 2), y = MCP.round(best.y, 2) },
              distance = MCP.round(dist, 2),
              effective_wire_reach = MCP.round(eff, 2),
              copper_connections = best.conn_count,
              at_max_connections = (not best.can_connect) or nil,
              network_id = best.network_id,
            }
            if dist <= eff * 2.0 and best.can_connect then
              local mx = math.floor((pc.x + best.x) * 0.5) + 0.5
              local my = math.floor((pc.y + best.y) * 0.5) + 0.5
              local bpos = { x = mx, y = my }
              pcall(function()
                if not surface.can_place_entity({ name = pc.name, position = { mx, my }, force = force }) then
                  local alt = surface.find_non_colliding_position(pc.name, { mx, my }, 2.5, 0.5)
                  if alt and (not fair or MCP.is_charted(surface, force, alt.x, alt.y)) then
                    bpos = MCP.P(alt)
                  end
                end
              end)
              e.suggested_bridge_position = bpos
              e.hint = string.format(
                "Pole at (%.1f, %.1f) will NOT auto-connect to powered grid: nearest powered %s at (%.1f, %.1f) is %.2f tiles away (max wire reach %.1f). Add a bridge pole near (%.1f, %.1f).",
                pc.x, pc.y, best.name, best.x, best.y, dist, eff, bpos.x, bpos.y
              )
            elseif pc.ex_full_conn > 0 then
              e.hint = string.format(
                "Pole at (%.1f, %.1f) is within wire reach of a powered pole that already has 5/5 copper connections; connect to another powered pole or add a relay pole.",
                pc.x, pc.y
              )
            else
              e.hint = string.format(
                "Pole at (%.1f, %.1f) will form an isolated unpowered island: nearest powered %s at (%.1f, %.1f) is %.2f tiles away (max wire reach %.1f, needs %d bridge pole(s)).",
                pc.x, pc.y, best.name, best.x, best.y, dist, eff, math.max(1, math.ceil(dist / eff) - 1)
              )
            end
          end
        end
      end
    end)
  end
  -- Dry-run underground pipe pairing validation against existing charted pipes and other batch pipes
  local unpaired_pipe_warnings = 0
  if #ug_pipe_checks > 0 then
    pcall(function()
      local dir_vec = {
        [0]  = { dx = 0,  dy = -1 },
        [4]  = { dx = 1,  dy = 0  },
        [8]  = { dx = 0,  dy = 1  },
        [12] = { dx = -1, dy = 0  },
      }
      local existing_ug = {}
      for _, pe in ipairs(surface.find_entities_filtered({ force = force, type = "pipe-to-ground" })) do
        if pe.valid and (not fair or MCP.is_charted(surface, force, pe.position.x, pe.position.y)) then
          local md, bn, bu = MCP.underground_pipe_proto_info(pe.prototype)
          local pd = pe.direction or 0
          existing_ug[#existing_ug + 1] = {
            source = "existing",
            name = pe.name,
            unit_number = pe.unit_number,
            x = pe.position.x,
            y = pe.position.y,
            dir = pd,
            surf_dir = (pd + bn) % 16,
            ug_dir = (pd + bu) % 16,
            max_dist = md,
          }
        end
      end
      for idx, up in ipairs(ug_pipe_checks) do
        local uvec = dir_vec[up.ug_dir]
        if uvec then
          local best_partner, best_d = nil, math.huge
          local best_mis, best_mis_kind, best_mis_d = nil, nil, math.huge
          local function consider(cand)
            local dx = cand.x - up.x
            local dy = cand.y - up.y
            if math.abs(dx) > 0.15 and math.abs(dy) > 0.15 then return end
            local dist = math.sqrt(dx * dx + dy * dy)
            if dist < 0.9 then return end
            local along = dx * uvec.dx + dy * uvec.dy
            local perp = math.abs(dx * uvec.dy - dy * uvec.dx)
            local eff_max = math.min(up.max_dist, cand.max_dist or up.max_dist)
            local opposite = (cand.ug_dir == up.surf_dir)
            if perp <= 0.15 and along >= 0.9 and along <= (eff_max + 0.15) and opposite then
              if along < best_d then
                best_d = along
                best_partner = cand
              end
            elseif perp <= 0.15 and dist <= (eff_max + 4.15) then
              local kind = nil
              if along > (eff_max + 0.15) and opposite then
                kind = "out_of_range"
              elseif along >= 0.9 and along <= (eff_max + 0.15) and not opposite then
                kind = "wrong_direction"
              elseif along <= -0.9 and math.abs(along) <= (eff_max + 0.15) then
                kind = "facing_away"
              end
              if kind and dist < best_mis_d then
                best_mis_d = dist
                best_mis = cand
                best_mis_kind = kind
              end
            end
          end
          for _, ep in ipairs(existing_ug) do consider(ep) end
          for j, bp in ipairs(ug_pipe_checks) do
            if j ~= idx then
              consider({
                source = "batch",
                batch_index = bp.entry.index,
                name = bp.name,
                x = bp.x,
                y = bp.y,
                dir = bp.dir,
                surf_dir = bp.surf_dir,
                ug_dir = bp.ug_dir,
                max_dist = bp.max_dist,
              })
            end
          end
          local e = up.entry
          e.will_pair = best_partner ~= nil
          if best_partner then
            e.paired_with = {
              source = best_partner.source,
              batch_index = best_partner.batch_index,
              unit_number = best_partner.unit_number,
              name = best_partner.name,
              position = { x = MCP.round(best_partner.x, 2), y = MCP.round(best_partner.y, 2) },
              direction = MCP.dir(best_partner.dir),
              distance = MCP.round(best_d, 2),
              gap_tiles = math.max(0, math.floor(best_d + 0.5) - 1),
            }
          elseif best_mis then
            unpaired_pipe_warnings = unpaired_pipe_warnings + 1
            e.warning = (best_mis_kind == "out_of_range") and "underground_pipe_out_of_range" or "underground_pipe_misaligned"
            e.nearby_unpaired_pipe = {
              source = best_mis.source,
              batch_index = best_mis.batch_index,
              unit_number = best_mis.unit_number,
              name = best_mis.name,
              position = { x = MCP.round(best_mis.x, 2), y = MCP.round(best_mis.y, 2) },
              direction = MCP.dir(best_mis.dir),
              distance = MCP.round(best_mis_d, 2),
              issue = best_mis_kind,
            }
            if best_mis_kind == "out_of_range" then
              e.hint = string.format(
                "Pipe at (%.1f, %.1f) will NOT pair with %s at (%.1f, %.1f): distance %.1f > max_underground_distance %d (move %d tile(s) closer).",
                up.x, up.y, best_mis.name, best_mis.x, best_mis.y, best_mis_d, up.max_dist, math.ceil(best_mis_d - up.max_dist)
              )
            elseif best_mis_kind == "wrong_direction" then
              e.hint = string.format(
                "Pipe at (%.1f, %.1f) (tunnel -> %s) will NOT pair with aligned %s at (%.1f, %.1f) facing '%s'; set partner direction='%s'. (In Factorio, pipe-to-ground direction is the ABOVE-GROUND stub; tunnel goes OPPOSITE.)",
                up.x, up.y, tostring(MCP.dir(up.ug_dir)), best_mis.name, best_mis.x, best_mis.y,
                tostring(MCP.dir(best_mis.dir)), tostring(MCP.dir(up.ug_dir))
              )
            else
              e.hint = string.format(
                "Pipe at (%.1f, %.1f) faces '%s' (tunnel goes '%s', away from %s at (%.1f, %.1f)). Flip this pipe to direction='%s' to pair underground.",
                up.x, up.y, tostring(MCP.dir(up.surf_dir)), tostring(MCP.dir(up.ug_dir)),
                best_mis.name, best_mis.x, best_mis.y, tostring(MCP.dir(up.ug_dir))
              )
            end
          end
        end
      end
    end)
  end
  return {
    mode = "check",
    total = #ents,
    ok_count = ok_count,
    failed_count = #ents - ok_count,
    natural_obstacle_conflicts = (natural_obstacle_conflicts > 0) and natural_obstacle_conflicts or nil,
    own_building_conflicts = (own_building_conflicts > 0) and own_building_conflicts or nil,
    isolated_pole_warnings = (isolated_pole_warnings > 0) and isolated_pole_warnings or nil,
    unpaired_pipe_warnings = (unpaired_pipe_warnings > 0) and unpaired_pipe_warnings or nil,
    results = MCP.arr(results),
  }
end

-- ==================== MODE: OFFSHORE PUMP (SHORELINE + BOILER SPACE) ====================
if mode == "offshore_pump" then
  local radius = math.max(16, math.min(200, tonumber(args.radius) or 120))
  local limit = math.max(1, math.min(8, tonumber(args.limit) or 5))
  local wnames = {}
  for _, tn in ipairs({ "water", "deepwater", "water-shallow", "water-mud", "water-green", "deepwater-green" }) do
    if prototypes.tile[tn] then wnames[#wnames + 1] = tn end
  end
  local wtiles = surface.find_tiles_filtered({
    area = { { ref_x - radius, ref_y - radius }, { ref_x + radius, ref_y + radius } },
    name = wnames,
  })
  -- Find water tiles adjacent to land (shoreline candidates)
  local wset = {}
  for i = 1, #wtiles do
    local p = wtiles[i].position
    wset[p.x .. "," .. p.y] = true
  end
  local shore = {}
  local dirs = {
    { dx = 0, dy = -1, dir = defines.direction.north },
    { dx = 1, dy = 0,  dir = defines.direction.east },
    { dx = 0, dy = 1,  dir = defines.direction.south },
    { dx = -1, dy = 0, dir = defines.direction.west },
  }
  local checked_land = {}
  for i = 1, #wtiles do
    local p = wtiles[i].position
    if not fair or MCP.is_charted(surface, force, p.x, p.y) then
      for _, d in ipairs(dirs) do
        local lx, ly = p.x + d.dx, p.y + d.dy
        local k = lx .. "," .. ly
        if not wset[k] and not checked_land[k] then
          checked_land[k] = true
          local dist2 = (lx - ref_x)^2 + (ly - ref_y)^2
          shore[#shore + 1] = { x = lx + 0.5, y = ly + 0.5, wx = p.x + 0.5, wy = p.y + 0.5, d2 = dist2 }
        end
      end
    end
  end
  table.sort(shore, function(a, b) return a.d2 < b.d2 end)

  local sites = {}
  local try_dirs = { defines.direction.north, defines.direction.east, defines.direction.south, defines.direction.west }
  for i = 1, math.min(#shore, 400) do
    if #sites >= limit then break end
    local c = shore[i]
    -- Test both the shoreline land tile and the adjacent water tile across all 4 cardinal directions
    local found_dir = nil
    local px, py = c.x, c.y
    for _, cand in ipairs({ { c.x, c.y }, { c.wx, c.wy } }) do
      for _, dir in ipairs(try_dirs) do
        if surface.can_place_entity({ name = "offshore-pump", position = cand, direction = dir, force = force, build_check_type = defines.build_check_type.manual }) then
          found_dir = dir
          px, py = cand[1], cand[2]
          break
        end
      end
      if found_dir then break end
    end
    if found_dir then
      -- Dedupe sites within 4 tiles of an already-found site
      local too_close = false
      for _, prev in ipairs(sites) do
        if (prev.pump.x - px)^2 + (prev.pump.y - py)^2 < 16 then too_close = true break end
      end
      if not too_close then
        -- Pump output side is opposite its intake (in Factorio, pump direction points OUT toward land/pipe!)
        local out_dx, out_dy = 0, 0
        if found_dir == defines.direction.north then out_dy = -1
        elseif found_dir == defines.direction.south then out_dy = 1
        elseif found_dir == defines.direction.east then out_dx = 1
        elseif found_dir == defines.direction.west then out_dx = -1 end
        local boiler_hint = { x = px + out_dx * 3, y = py + out_dy * 3 }
        local boiler_free = surface.find_non_colliding_position("boiler", boiler_hint, 6, 0.5)
        sites[#sites + 1] = {
          distance = MCP.round(math.sqrt(c.d2), 1),
          pump = { name = "offshore-pump", x = px, y = py, direction = MCP.dir(found_dir) },
          boiler_area_hint = boiler_free and MCP.P(boiler_free) or MCP.P(boiler_hint),
        }
      end
    end
  end
  if args._stream_fx and #sites > 0 then
    local p = sites[1].pump
    MCP.fx_area(surface, force, { { p.x - 1.5, p.y - 1.5 }, { p.x + 1.5, p.y + 1.5 } }, "[AI] 抽水泵推荐位", { r = 0.25, g = 0.85, b = 1.0, a = 0.95 }, 600)
  end
  return { mode = "offshore_pump", count = #sites, sites = MCP.arr(sites) }
end

-- ==================== MODE: MINING DRILL (ORE PATCH + EXACT DROP POSITION) ====================
if mode == "mining_drill" then
  local drill_name = args.entity or "burner-mining-drill"
  local proto = prototypes.entity[drill_name]
  if not proto then MCP.err("unknown drill entity '" .. tostring(drill_name) .. "'") end
  local resource_name = args.resource or args.name or "iron-ore"
  local radius = math.max(16, math.min(200, tonumber(args.radius) or 120))
  local count = math.max(1, math.min(12, tonumber(args.count) or 4))
  local dir = parse_dir(args.direction)

  local ores = surface.find_entities_filtered({
    area = { { ref_x - radius, ref_y - radius }, { ref_x + radius, ref_y + radius } },
    type = "resource",
    name = resource_name,
  })
  local cands = {}
  for _, e in ipairs(ores) do
    local p = e.position
    if not fair or MCP.is_charted(surface, force, p.x, p.y) then
      cands[#cands + 1] = { x = math.floor(p.x) + 0.5, y = math.floor(p.y) + 0.5, d2 = (p.x - ref_x)^2 + (p.y - ref_y)^2 }
    end
  end
  table.sort(cands, function(a, b) return a.d2 < b.d2 end)

  local bb = proto.collision_box
  local w = bb and math.ceil(bb.right_bottom.x - bb.left_top.x) or 2
  local h = bb and math.ceil(bb.right_bottom.y - bb.left_top.y) or 2
  local half_w, half_h = w * 0.5, h * 0.5
  -- For even-sized entities (2x2 burner drill), center sits on integer coords; odd (3x3 electric drill) on .5 coords
  local snap = function(v, size)
    if size % 2 == 0 then return math.floor(v + 0.5) else return math.floor(v) + 0.5 end
  end

  local sites = {}
  local seen = {}
  local try_dirs = args.direction ~= nil and { dir } or { defines.direction.east, defines.direction.south, defines.direction.west, defines.direction.north }
  for i = 1, math.min(#cands, 350) do
    if #sites >= count then break end
    local cx = snap(cands[i].x, w)
    local cy = snap(cands[i].y, h)
    local key = cx .. "," .. cy
    if not seen[key] then
      seen[key] = true
      -- Ensure non-overlapping with already chosen drills
      local overlap = false
      for _, prev in ipairs(sites) do
        if math.abs(prev.x - cx) < w and math.abs(prev.y - cy) < h then overlap = true break end
      end
      if not overlap then
        for _, d in ipairs(try_dirs) do
          if surface.can_place_entity({ name = drill_name, position = { cx, cy }, direction = d, force = force, build_check_type = defines.build_check_type.manual }) then
            -- Compute exact drop_position right outside the drill's output edge
            local drop_x, drop_y = cx, cy
            if d == defines.direction.north then drop_y = cy - half_h - 0.5
            elseif d == defines.direction.south then drop_y = cy + half_h + 0.5
            elseif d == defines.direction.east then drop_x = cx + half_w + 0.5
            elseif d == defines.direction.west then drop_x = cx - half_w - 0.5 end
            -- Suggest 2x2 stone-furnace center that directly receives from drop_position
            local furn_x, furn_y = cx, cy
            if d == defines.direction.north then furn_y = cy - half_h - 1.0
            elseif d == defines.direction.south then furn_y = cy + half_h + 1.0
            elseif d == defines.direction.east then furn_x = cx + half_w + 1.0
            elseif d == defines.direction.west then furn_x = cx - half_w - 1.0 end
            local can_furn = surface.can_place_entity({ name = "stone-furnace", position = { furn_x, furn_y }, force = force, build_check_type = defines.build_check_type.manual })
            sites[#sites + 1] = {
              name = drill_name,
              x = cx,
              y = cy,
              direction = MCP.dir(d),
              distance = MCP.round(math.sqrt(cands[i].d2), 1),
              drop_position = { x = drop_x, y = drop_y },
              direct_furnace_position = can_furn and { x = furn_x, y = furn_y } or nil,
            }
            break
          end
        end
      end
    end
  end
  if args._stream_fx and #sites > 0 then
    local s0 = sites[1]
    MCP.fx_area(surface, force, { { s0.x - half_w, s0.y - half_h }, { s0.x + half_w, s0.y + half_h } }, "[AI] 采矿机推荐位", { r = 1.0, g = 0.78, b = 0.22, a = 0.95 }, 600)
  end
  return { mode = "mining_drill", drill = drill_name, resource = resource_name, count = #sites, sites = MCP.arr(sites) }
end

-- ==================== MODE: AREA (CLEAR WxH BUILDABLE RECTANGLE) ====================
local width = math.max(2, math.min(40, math.floor(tonumber(args.width) or 8)))
local height = math.max(2, math.min(40, math.floor(tonumber(args.height) or 8)))
local radius = math.max(12, math.min(160, tonumber(args.radius) or 64))
local explicit_step = args.step ~= nil
local step = math.max(2, math.floor(tonumber(args.step) or 4))
local allow_trees = args.allow_trees ~= false
local hw, hh = width * 0.5, height * 0.5

local bad_tile_names = {}
for name, tp in pairs(prototypes.tile) do
  if name:find("water") or name:find("lava") or name:find("oil%-ocean") or name:find("out%-of%-map") or name:find("empty%-space") then
    bad_tile_names[#bad_tile_names + 1] = name
  end
end

local best = nil
local evals = 0
local max_evals = 900
local budget_hit = false
local r = 0
while r <= radius do
  -- Exact branch-and-bound: every point on ring r has Euclidean distance >= r,
  -- so score = dist + tree_penalty + char_penalty >= r. No later ring can beat best.score.
  if best and r >= best.score then break end
  if evals >= max_evals then budget_hit = true break end
  local cur_step = (not explicit_step and r >= 48) and math.max(step, 8) or step
  local rings = (r == 0) and { { 0, 0 } } or {}
  if r > 0 then
    for dx = -r, r, cur_step do
      rings[#rings + 1] = { dx, -r }
      rings[#rings + 1] = { dx, r }
    end
    for dy = -r + cur_step, r - cur_step, cur_step do
      rings[#rings + 1] = { -r, dy }
      rings[#rings + 1] = { r, dy }
    end
  end
  for _, off in ipairs(rings) do
    if evals >= max_evals then budget_hit = true break end
    local cx = math.floor(ref_x + off[1])
    local cy = math.floor(ref_y + off[2])
    local dist = math.sqrt((cx - ref_x)^2 + (cy - ref_y)^2)
    if not best or dist < best.score then
      local x1, y1, x2, y2 = cx - hw, cy - hh, cx + hw, cy + hh
      if charted_box(x1, y1, x2, y2) then
        evals = evals + 1
        local blocked_tiles = (#bad_tile_names > 0)
          and surface.count_tiles_filtered({ area = { { x1, y1 }, { x2, y2 } }, name = bad_tile_names, limit = 1 })
          or 0
        if blocked_tiles == 0 then
          local ents = surface.find_entities_filtered({ area = { { x1, y1 }, { x2, y2 } } })
          local hard_block = false
          local has_char = false
          local trees = {}
          for _, e in ipairs(ents) do
            local et = e.type
            if et == "tree" or et == "simple-entity" then
              if not allow_trees then hard_block = true break end
              if #trees < 12 then trees[#trees + 1] = { name = e.name, type = et, position = MCP.P(e.position) } end
            elseif et == "character" then
              has_char = true
            elseif et ~= "resource" and et ~= "corpse" and et ~= "item-entity" and et ~= "fish" then
              hard_block = true
              break
            end
          end
          if not hard_block then
            -- Prefer an immediately buildable spot right beside the engineer rather than directly under its feet
            local score = dist + (#trees * 3.0) + (has_char and 12.0 or 0.0)
            if not best or score < best.score then
              best = {
                score = score,
                center = { x = cx, y = cy },
                area = { left_top = { x = x1, y = y1 }, right_bottom = { x = x2, y = y2 } },
                distance = MCP.round(dist, 1),
                trees_to_clear = MCP.arr(trees),
                tree_count = #trees,
                contains_character = has_char or nil,
              }
            end
          end
        end
      end
    end
  end
  if best and best.tree_count == 0 and not best.contains_character then break end
  r = r + cur_step
end

if not best then
  return { mode = "area", found = false, width = width, height = height, searched_radius = radius, search_budget_reached = budget_hit or nil }
end
if args._stream_fx then
  MCP.fx_area(surface, force, best.area, string.format("[AI] 推荐建厂空地 %dx%d", width, height), { r = 0.35, g = 0.95, b = 0.65, a = 0.95 }, 600)
end
best.score = nil
best.mode = "area"
best.found = true
best.width = width
best.height = height
return best
