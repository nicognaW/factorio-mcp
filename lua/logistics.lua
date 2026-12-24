-- logistics: logistic networks (robots, storage contents) and optional spatial roboport coverage
local force = MCP.force(args)
local target_surf_obj = args.surface and MCP.surface(args) or nil
local target_surface = target_surf_obj and target_surf_obj.name or nil
local item_limit = args.limit or 50
local net_limit = args.network_limit or 25
local cov_area = MCP.area(args, nil)
local include_coverage = (args.include_coverage == true) or (cov_area ~= nil)
local all_nets = {}
for sname, nets in pairs(force.logistic_networks) do
  if not target_surface or sname == target_surface then
    for _, net in pairs(nets) do
      local robots_total = (net.all_logistic_robots or 0) + (net.all_construction_robots or 0)
      local e = {
        surface = sname, network_id = net.network_id,
        robots = { total = net.all_logistic_robots, available = net.available_logistic_robots, construction_total = net.all_construction_robots, construction_available = net.available_construction_robots },
        roboports = #net.cells,
        _score = robots_total * 1000 + #net.cells,
      }
      pcall(function()
        local c = {}
        local list = {}
        for _, it in pairs(net.get_contents()) do list[#list + 1] = it end
        table.sort(list, function(a, b) return a.count > b.count end)
        for i = 1, math.min(#list, item_limit) do
          local it = list[i]
          c[#c + 1] = { name = it.name, quality = it.quality ~= "normal" and it.quality or nil, count = it.count }
        end
        e.contents = MCP.arr(c)
        e.distinct_items = #list
      end)
      pcall(function() if net.cells[1] then e.sample_position = MCP.P(net.cells[1].owner.position) end end)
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

return {
  force = force.name,
  network_count = #all_nets,
  truncated = #all_nets > #out or nil,
  networks = MCP.arr(out),
  coverage = coverage,
}
