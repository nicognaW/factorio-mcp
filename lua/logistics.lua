-- logistics: logistic networks (robots, storage contents) and optional spatial roboport coverage
local force = MCP.force(args)
local target_surf_obj = args.surface and MCP.surface(args) or nil
local target_surface = target_surf_obj and target_surf_obj.name or nil
local item_limit = args.limit or 50
local net_limit = args.network_limit or 25
local cov_area = MCP.area(args, nil)
local include_coverage = (args.include_coverage == true) or (cov_area ~= nil)
local all_nets = {}
local total_roboports = 0
local total_construction_robots = 0
local total_logistic_robots = 0
local storage_cbots = 0
local storage_lbots = 0
local logistic_storage_totals = {}
local sample_roboport = nil
for sname, nets in pairs(force.logistic_networks) do
  if not target_surface or sname == target_surface then
    for _, net in pairs(nets) do
      local cb = net.all_construction_robots or 0
      local lb = net.all_logistic_robots or 0
      local ncells = #net.cells
      total_roboports = total_roboports + ncells
      total_construction_robots = total_construction_robots + cb
      total_logistic_robots = total_logistic_robots + lb
      local robots_total = lb + cb
      local e = {
        surface = sname, network_id = net.network_id,
        robots = { total = lb, available = net.available_logistic_robots, construction_total = cb, construction_available = net.available_construction_robots },
        roboports = ncells,
        _score = robots_total * 1000 + ncells,
      }
      pcall(function()
        local c = {}
        local list = {}
        for _, it in pairs(net.get_contents()) do
          list[#list + 1] = it
          if it.name then
            logistic_storage_totals[it.name] = (logistic_storage_totals[it.name] or 0) + (it.count or 0)
          end
          if it.name == "construction-robot" then storage_cbots = storage_cbots + (it.count or 0) end
          if it.name == "logistic-robot" then storage_lbots = storage_lbots + (it.count or 0) end
        end
        table.sort(list, function(a, b) return a.count > b.count end)
        for i = 1, math.min(#list, item_limit) do
          local it = list[i]
          c[#c + 1] = { name = it.name, quality = it.quality ~= "normal" and it.quality or nil, count = it.count }
        end
        e.contents = MCP.arr(c)
        e.distinct_items = #list
      end)
      pcall(function()
        if net.cells[1] and net.cells[1].owner and net.cells[1].owner.valid then
          local ow = net.cells[1].owner
          e.sample_position = MCP.P(ow.position)
          if not sample_roboport then
            sample_roboport = {
              name = ow.name,
              unit_number = ow.unit_number,
              position = MCP.P(ow.position),
              surface = sname,
            }
          end
        end
      end)
      all_nets[#all_nets + 1] = e
    end
  end
end
table.sort(all_nets, function(a, b) return a._score > b._score end)
local out = {}
for i = 1, math.min(#all_nets, net_limit) do
  all_nets[i]._score = nil
  out[i] = all_nets[i]
end

local coverage = nil
if include_coverage then
  pcall(function()
    local surf = target_surf_obj or MCP.surface(args)
    local fair = args._fair_play == true
    local cell_limit = math.max(8, math.min(200, math.floor(tonumber(args.roboport_limit) or 80)))
    local rflt = { force = force, type = "roboport" }
    if cov_area then rflt.area = cov_area end
    local rports = surf.find_entities_filtered(rflt)
    local cells = {}
    local all_cells_geo = {}
    local by_net = {}
    local net_ids = {}
    for i = 1, #rports do
      local rp = rports[i]
      if rp.valid and (not fair or MCP.can_see(surf, force, rp)) then
        local cell = nil
        pcall(function() cell = rp.logistic_cell end)
        if cell and cell.valid then
          local pos = rp.position
          local lr = cell.logistic_radius or 0
          local cr = cell.construction_radius or 0
          local nid = nil
          pcall(function() nid = cell.logistic_network and cell.logistic_network.network_id end)
          local nb_ids = {}
          pcall(function()
            for _, nb in pairs(cell.neighbours or {}) do
              if nb and nb.valid and nb.owner and nb.owner.valid and nb.owner.unit_number then
                nb_ids[#nb_ids + 1] = nb.owner.unit_number
              end
            end
          end)
          local geo = {
            name = rp.name,
            unit_number = rp.unit_number,
            x = pos.x,
            y = pos.y,
            lr = lr,
            cr = cr,
            nid = nid,
          }
          all_cells_geo[#all_cells_geo + 1] = geo
          if nid ~= nil then
            if not by_net[nid] then
              by_net[nid] = {}
              net_ids[#net_ids + 1] = nid
            end
            by_net[nid][#by_net[nid] + 1] = geo
          end
          if #cells < cell_limit then
            cells[#cells + 1] = {
              name = rp.name,
              unit_number = rp.unit_number,
              position = MCP.P(pos),
              network_id = nid,
              logistic_radius = lr,
              construction_radius = cr,
              logistic_area = {
                left_top = { x = MCP.round(pos.x - lr, 1), y = MCP.round(pos.y - lr, 1) },
                right_bottom = { x = MCP.round(pos.x + lr, 1), y = MCP.round(pos.y + lr, 1) },
              },
              construction_area = {
                left_top = { x = MCP.round(pos.x - cr, 1), y = MCP.round(pos.y - cr, 1) },
                right_bottom = { x = MCP.round(pos.x + cr, 1), y = MCP.round(pos.y + cr, 1) },
              },
              stationed_logistic = cell.stationed_logistic_robot_count or 0,
              stationed_construction = cell.stationed_construction_robot_count or 0,
              charging_robots = cell.charging_robot_count or 0,
              to_charge_robots = cell.to_charge_robot_count or 0,
              neighbours = (#nb_ids > 0) and MCP.arr(nb_ids) or nil,
            }
          end
        end
      end
    end

    -- Detect disconnected roboport networks and suggest bridge coordinates
    table.sort(net_ids)
    local bridges = {}
    local cap_n = math.min(#net_ids, 12)
    for i = 1, cap_n do
      for j = i + 1, cap_n do
        local ga, gb = by_net[net_ids[i]], by_net[net_ids[j]]
        local best_cheb, ba, bb = 1e18, nil, nil
        for _, a in ipairs(ga) do
          for _, b in ipairs(gb) do
            local cd = math.max(math.abs(a.x - b.x), math.abs(a.y - b.y))
            if cd < best_cheb then
              best_cheb = cd
              ba, bb = a, b
            end
          end
        end
        if ba and bb then
          local gap = math.max(0, best_cheb - (ba.lr + bb.lr))
          bridges[#bridges + 1] = {
            from_network_id = ba.nid,
            to_network_id = bb.nid,
            from_roboport = { unit_number = ba.unit_number, position = MCP.P({ x = ba.x, y = ba.y }) },
            to_roboport = { unit_number = bb.unit_number, position = MCP.P({ x = bb.x, y = bb.y }) },
            chebyshev_distance = MCP.round(best_cheb, 1),
            logistic_gap_tiles = MCP.round(gap, 1),
            suggested_bridge_anchor = {
              x = MCP.round((ba.x + bb.x) * 0.5, 1),
              y = MCP.round((ba.y + bb.y) * 0.5, 1),
            },
          }
        end
      end
    end
    table.sort(bridges, function(a, b) return a.chebyshev_distance < b.chebyshev_distance end)

    -- Check uncovered entity ghosts against construction coverage rectangles
    local gflt = { force = force, type = "entity-ghost" }
    if cov_area then gflt.area = cov_area end
    local ghosts = surf.find_entities_filtered(gflt)
    local uncovered_total = 0
    local uncovered_samples = {}
    local ugx, ugy = 0, 0
    for i = 1, #ghosts do
      local g = ghosts[i]
      if g.valid and (not fair or MCP.can_see(surf, force, g)) then
        local gp = g.position
        local covered = false
        for ci = 1, #all_cells_geo do
          local cg = all_cells_geo[ci]
          if math.abs(gp.x - cg.x) <= cg.cr and math.abs(gp.y - cg.y) <= cg.cr then
            covered = true
            break
          end
        end
        if not covered then
          uncovered_total = uncovered_total + 1
          ugx = ugx + gp.x
          ugy = ugy + gp.y
          if #uncovered_samples < 12 then
            uncovered_samples[#uncovered_samples + 1] = {
              ghost_name = g.ghost_name,
              position = MCP.P(gp),
            }
          end
        end
      end
    end
    local next_anchor = nil
    if uncovered_total > 0 then
      next_anchor = {
        x = MCP.round(ugx / uncovered_total, 1),
        y = MCP.round(ugy / uncovered_total, 1),
      }
    end

    coverage = {
      surface = surf.name,
      area = cov_area and {
        left_top = { x = cov_area[1][1], y = cov_area[1][2] },
        right_bottom = { x = cov_area[2][1], y = cov_area[2][2] },
      } or nil,
      roboport_count = #all_cells_geo,
      cells_truncated = (#all_cells_geo > #cells) or nil,
      cells = MCP.arr(cells),
      disconnected_network_bridges = (#bridges > 0) and MCP.arr(bridges) or nil,
      uncovered_ghosts_total = uncovered_total,
      uncovered_ghosts = (#uncovered_samples > 0) and MCP.arr(uncovered_samples) or nil,
      suggested_next_roboport_anchor = next_anchor,
    }
  end)
end

-- Proactive zero-bot roboport diagnostic + trapped plain-chest ghost-item detector +
-- zero-cheat hazard-roboport (suicide-bridge into enemy nests/active attack zones) detector
-- (single-pass own-force & charted-only scan; zero cheats, fog-of-war respected!)
local pending_ghosts = nil
local empty_roboport_warning = nil
local ghost_items_trapped_in_plain_chests = nil
local hazard_roboports = nil
local action_nudge = nil
if total_roboports > 0 then
  pcall(function()
    local surf = target_surf_obj or MCP.surface(args)
    local fair = args._fair_play == true
    pending_ghosts = surf.count_entities_filtered({ force = force, type = "entity-ghost" })

    -- Zero-cheat hazard roboport check: detect roboports whose construction zone overlaps
    -- charted enemy spawners/worms or own-force active entity_under_attack/entity_destroyed alerts
    -- (prevents construction bots flying straight into enemy fire and getting wiped out).
    local hazard_list = {}
    pcall(function()
      local attack_pts = {}
      local pl = nil
      for _, p in pairs(game.connected_players) do
        if p.valid and p.force == force then pl = p break end
      end
      if not pl then
        for _, p in pairs(game.players) do
          if p.valid and p.force == force then pl = p break end
        end
      end
      if pl then
        local raw = pl.get_alerts({ surface = surf })
        local by_type = raw and raw[surf.index]
        if by_type then
          for _, atype in ipairs({ defines.alert_type.entity_destroyed, defines.alert_type.entity_under_attack }) do
            if atype then
              for _, al in ipairs(by_type[atype] or {}) do
                if al.position then
                  attack_pts[#attack_pts + 1] = { x = al.position.x, y = al.position.y }
                end
              end
            end
          end
        end
      end

      local enemy_pts = {}
      local enemies = surf.find_entities_filtered({ type = { "unit-spawner", "turret" } })
      for i = 1, #enemies do
        local en = enemies[i]
        if en.valid and en.force ~= force and (not fair or MCP.can_see(surf, force, en)) then
          enemy_pts[#enemy_pts + 1] = {
            x = en.position.x,
            y = en.position.y,
            is_spawner = (en.type == "unit-spawner"),
          }
        end
      end

      if #attack_pts > 0 or #enemy_pts > 0 then
        local seen_rp = {}
        local nets_on_surf = force.logistic_networks[surf.name] or {}
        for _, net in pairs(nets_on_surf) do
          for _, cell in pairs(net.cells or {}) do
            local ow = cell and cell.valid and cell.owner
            if ow and ow.valid and ow.unit_number and not seen_rp[ow.unit_number] then
              seen_rp[ow.unit_number] = true
              local rx, ry = ow.position.x, ow.position.y
              local cr = cell.construction_radius or 25
              local reach = cr + 8
              local sp_cnt, wm_cnt, al_cnt = 0, 0, 0
              local best_d2, best_pos = 1e18, nil
              for i = 1, #enemy_pts do
                local ep = enemy_pts[i]
                if math.abs(ep.x - rx) <= reach and math.abs(ep.y - ry) <= reach then
                  if ep.is_spawner then sp_cnt = sp_cnt + 1 else wm_cnt = wm_cnt + 1 end
                  local dx, dy = ep.x - rx, ep.y - ry
                  local d2 = dx * dx + dy * dy
                  if d2 < best_d2 then best_d2 = d2; best_pos = ep end
                end
              end
              for i = 1, #attack_pts do
                local ap = attack_pts[i]
                if math.abs(ap.x - rx) <= reach and math.abs(ap.y - ry) <= reach then
                  al_cnt = al_cnt + 1
                  local dx, dy = ap.x - rx, ap.y - ry
                  local d2 = dx * dx + dy * dy
                  if d2 < best_d2 then best_d2 = d2; best_pos = ap end
                end
              end
              if sp_cnt > 0 or wm_cnt > 0 or al_cnt > 0 then
                hazard_list[#hazard_list + 1] = {
                  name = ow.name,
                  unit_number = ow.unit_number,
                  network_id = net.network_id,
                  position = MCP.P(ow.position),
                  construction_radius = cr,
                  nearby_spawners = sp_cnt,
                  nearby_worms = wm_cnt,
                  attack_alerts = al_cnt,
                  nearest_threat_pos = best_pos and MCP.P(best_pos) or nil,
                  _score = al_cnt * 10 + sp_cnt * 3 + wm_cnt,
                }
              end
            end
          end
        end
        if #hazard_list > 0 then
          table.sort(hazard_list, function(a, b) return a._score > b._score end)
          local capped_hz = {}
          for i = 1, math.min(#hazard_list, 6) do
            hazard_list[i]._score = nil
            capped_hz[i] = hazard_list[i]
          end
          hazard_roboports = MCP.arr(capped_hz)
        end
      end
    end)

    -- Map unbuilt ghost item names that are currently MISSING (0) in logistic network storage
    local missing_ghost_items = {}
    local has_missing_ghost_items = false
    if (pending_ghosts or 0) > 0 then
      local ghosts = surf.find_entities_filtered({ force = force, type = "entity-ghost", limit = 400 })
      for i = 1, #ghosts do
        local g = ghosts[i]
        if g.valid and (not fair or MCP.can_see(surf, force, g)) then
          local gn = g.ghost_name
          if gn and (logistic_storage_totals[gn] or 0) == 0 then
            missing_ghost_items[gn] = (missing_ghost_items[gn] or 0) + 1
            has_missing_ghost_items = true
          end
        end
      end
    end

    local need_cbot_scan = (total_construction_robots == 0)
    local backpack_cbots = 0
    local chest_cbots = 0
    local sample_chest = nil
    local trapped_by_item = {}

    if need_cbot_scan then
      local agents = storage and storage.__factorio_mcp_agents
      local ai_rec = agents and agents["ai"]
      if ai_rec and ai_rec.entity and ai_rec.entity.valid then
        local ainv = ai_rec.entity.get_main_inventory()
        if ainv and ainv.valid then
          backpack_cbots = ainv.get_item_count("construction-robot") or 0
        end
      end
    end

    if need_cbot_scan or has_missing_ghost_items then
      local c_types = need_cbot_scan and { "container", "logistic-container" } or { "container" }
      local chests = surf.find_entities_filtered({ force = force, type = c_types })
      for i = 1, #chests do
        local ch = chests[i]
        if ch.valid and (not fair or MCP.can_see(surf, force, ch)) then
          local inv = ch.get_inventory(defines.inventory.chest)
          if inv and inv.valid then
            if need_cbot_scan then
              local cnt = inv.get_item_count("construction-robot") or 0
              if cnt > 0 then
                chest_cbots = chest_cbots + cnt
                if not sample_chest then
                  sample_chest = {
                    name = ch.name,
                    unit_number = ch.unit_number,
                    position = MCP.P(ch.position),
                    count = cnt,
                  }
                end
              end
            end
            if has_missing_ghost_items and ch.type == "container" then
              for gname, gcnt in pairs(missing_ghost_items) do
                local ic = inv.get_item_count(gname) or 0
                if ic > 0 then
                  local rec = trapped_by_item[gname]
                  if not rec then
                    rec = {
                      item = gname,
                      ghosts_waiting = gcnt,
                      logistic_storage_count = 0,
                      trapped_total = 0,
                      sample_chest = {
                        name = ch.name,
                        unit_number = ch.unit_number,
                        position = MCP.P(ch.position),
                        count = ic,
                      },
                    }
                    trapped_by_item[gname] = rec
                  elseif ic > rec.sample_chest.count then
                    rec.sample_chest = {
                      name = ch.name,
                      unit_number = ch.unit_number,
                      position = MCP.P(ch.position),
                      count = ic,
                    }
                  end
                  rec.trapped_total = rec.trapped_total + ic
                end
              end
            end
          end
        end
      end
    end

    local trapped_list = {}
    for _, rec in pairs(trapped_by_item) do
      trapped_list[#trapped_list + 1] = rec
    end
    if #trapped_list > 0 then
      table.sort(trapped_list, function(a, b)
        if a.ghosts_waiting ~= b.ghosts_waiting then
          return a.ghosts_waiting > b.ghosts_waiting
        end
        return a.trapped_total > b.trapped_total
      end)
      local capped = {}
      for i = 1, math.min(#trapped_list, 8) do
        capped[i] = trapped_list[i]
      end
      ghost_items_trapped_in_plain_chests = MCP.arr(capped)
    end

    if need_cbot_scan then
      local producing_assemblers = 0
      local asms = surf.find_entities_filtered({ force = force, type = "assembling-machine" })
      for i = 1, #asms do
        local am = asms[i]
        if am.valid then
          local rec = am.get_recipe()
          if rec and rec.name == "construction-robot" then
            producing_assemblers = producing_assemblers + 1
          end
        end
      end
      local rp_unit = sample_roboport and sample_roboport.unit_number or "?"
      local loc_hint
      if backpack_cbots > 0 then
        loc_hint = string.format(
          "YOU ALREADY HAVE %d construction-robot(s) in backpack -> insert into roboport unit_number=%s via ai_transfer NOW!",
          backpack_cbots, tostring(rp_unit)
        )
      elseif chest_cbots > 0 and sample_chest then
        loc_hint = string.format(
          "FOUND %d idle construction-robot(s) sitting in chest #%s at (%.0f, %.0f) -> fetch via ai_fetch_items(items=['construction-robot']) and insert into roboport unit_number=%s via ai_transfer NOW!",
          chest_cbots, tostring(sample_chest.unit_number), sample_chest.position.x, sample_chest.position.y, tostring(rp_unit)
        )
      elseif producing_assemblers > 0 then
        loc_hint = string.format(
          "%d assembler(s) set to construction-robot but 0 bots deployed -> run diagnose_product(item='construction-robot') to unblock output and insert bots into roboport unit_number=%s!",
          producing_assemblers, tostring(rp_unit)
        )
      else
        loc_hint = string.format(
          "0 construction-robot(s) in backpack/chests/assemblers -> craft or automate construction-robot and insert into roboport unit_number=%s via ai_transfer!",
          tostring(rp_unit)
        )
      end
      empty_roboport_warning = {
        roboports = total_roboports,
        construction_bots = 0,
        logistic_bots = total_logistic_robots,
        pending_ghosts = pending_ghosts,
        sample_roboport = sample_roboport,
        idle_construction_robots_found = {
          in_backpack = backpack_cbots,
          in_chests = chest_cbots,
          in_logistic_storage = storage_cbots,
          sample_chest = sample_chest,
        },
        producing_assemblers = producing_assemblers,
        hint = string.format(
          "EMPTY ROBOPORT NETWORK: %d roboport(s) deployed with 0 construction_robots while %d ghost(s) wait unbuilt! DO NOT claim robots will build/repair until bots are inserted! %s",
          total_roboports, pending_ghosts or 0, loc_hint
        ),
      }
      if (pending_ghosts or 0) >= 5 or backpack_cbots > 0 or chest_cbots > 0 then
        action_nudge = empty_roboport_warning.hint
      end
    end

    if hazard_roboports and type(hazard_roboports) == "table" and #hazard_roboports > 0 then
      local h1 = hazard_roboports[1]
      local hz_nudge = string.format(
        "CRITICAL ROBOPORT SUICIDE BRIDGE: %d roboport(s) (worst #%s at (%.0f, %.0f), spawners=%d, worms=%d, attack_alerts=%d) have construction zones overlapping enemy nests/active attack zone — bots dispatched here risk total wipeout! Disconnect/mine hazard roboport(s) BEFORE inserting more construction-robots!",
        #hazard_roboports,
        tostring(h1.unit_number),
        h1.position.x,
        h1.position.y,
        h1.nearby_spawners or 0,
        h1.nearby_worms or 0,
        h1.attack_alerts or 0
      )
      if action_nudge then
        action_nudge = hz_nudge .. " | " .. action_nudge
      else
        action_nudge = hz_nudge
      end
    end

    if not action_nudge and trapped_list[1] then
      local t1 = trapped_list[1]
      action_nudge = string.format(
        "GHOST SUPPLY TRAPPED IN PLAIN CHEST: %d '%s' ghost(s) waiting with 0 in logistic storage, while %d sit in plain %s #%s at (%.0f, %.0f) -> fast-replace with passive-provider-chest/storage-chest via ai_place(replace_existing=true) so construction bots can use them!",
        t1.ghosts_waiting, t1.item, t1.trapped_total, t1.sample_chest.name,
        tostring(t1.sample_chest.unit_number), t1.sample_chest.position.x, t1.sample_chest.position.y
      )
    end
  end)
end

return {
  force = force.name,
  network_count = #all_nets,
  total_roboports = total_roboports,
  total_construction_robots = total_construction_robots,
  total_logistic_robots = total_logistic_robots,
  pending_ghosts = pending_ghosts,
  empty_roboport_warning = empty_roboport_warning,
  hazard_roboports = hazard_roboports,
  ghost_items_trapped_in_plain_chests = ghost_items_trapped_in_plain_chests,
  action_nudge = action_nudge,
  truncated = #all_nets > #out or nil,
  networks = MCP.arr(out),
  coverage = coverage,
}
