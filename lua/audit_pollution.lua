-- audit_pollution: Fair-play chunk-level pollution/spore cloud, emission/absorption stats,
-- enemy evolution breakdown, and charted spawner threat ranking (zero fog-of-war leaks).
local surface = MCP.surface(args)
local force = MCP.force(args)
local fair = args._fair_play == true
local area = MCP.area(args, nil)
local margin_chunks = math.max(0, math.min(6, math.floor(tonumber(args.threat_margin_chunks) or 2)))
local top_n = math.max(1, math.min(50, math.floor(tonumber(args.top_chunks) or 15)))
local spawner_limit = math.max(1, math.min(64, math.floor(tonumber(args.spawner_limit) or 24)))
local pidx = defines.flow_precision_index
local prec_name = args.precision or "one_minute"
local precision = pidx[prec_name] or pidx.one_minute

local pollutant_type = nil
pcall(function()
  local pt = surface.pollutant_type
  if pt then pollutant_type = pt.name or tostring(pt) end
end)

local area_cx0, area_cy0, area_cx1, area_cy1 = nil, nil, nil, nil
if area then
  area_cx0 = math.floor(area[1][1] / 32)
  area_cy0 = math.floor(area[1][2] / 32)
  area_cx1 = math.floor(area[2][1] / 32)
  area_cy1 = math.floor(area[2][2] / 32)
end

local charted_chunks = 0
local polluted_chunks = 0
local charted_poll_sum = 0
local max_chunk_poll = 0
local cloud_x0, cloud_y0, cloud_x1, cloud_y1 = nil, nil, nil, nil
local polluted_grid = {}
local top_chunks = {}
local scanned_chunks = 0
local max_chunks_cap = 16000

local function scan_chunk(cx, cy)
  local wx, wy = cx * 32 + 16, cy * 32 + 16
  local visible = (not fair) or MCP.is_charted(surface, force, wx, wy)
  if not visible then return end
  charted_chunks = charted_chunks + 1
  local p = surface.get_pollution({ wx, wy }) or 0
  if p > 0.01 then
    charted_poll_sum = charted_poll_sum + p
    if p > max_chunk_poll then max_chunk_poll = p end
    if p >= 1.0 then
      polluted_chunks = polluted_chunks + 1
      local col = polluted_grid[cx]
      if not col then col = {} polluted_grid[cx] = col end
      col[cy] = p
      local tx0, ty0, tx1, ty1 = cx * 32, cy * 32, cx * 32 + 32, cy * 32 + 32
      if not cloud_x0 or tx0 < cloud_x0 then cloud_x0 = tx0 end
      if not cloud_y0 or ty0 < cloud_y0 then cloud_y0 = ty0 end
      if not cloud_x1 or tx1 > cloud_x1 then cloud_x1 = tx1 end
      if not cloud_y1 or ty1 > cloud_y1 then cloud_y1 = ty1 end
      top_chunks[#top_chunks + 1] = {
        chunk = { x = cx, y = cy },
        center = { x = wx, y = wy },
        pollution = MCP.round(p, 1),
      }
    end
  end
end

if area_cx0 then
  for cx = area_cx0, area_cx1 do
    for cy = area_cy0, area_cy1 do
      scanned_chunks = scanned_chunks + 1
      if scanned_chunks > max_chunks_cap then break end
      if surface.is_chunk_generated({ cx, cy }) then
        scan_chunk(cx, cy)
      end
    end
    if scanned_chunks > max_chunks_cap then break end
  end
else
  for ch in surface.get_chunks() do
    scanned_chunks = scanned_chunks + 1
    if scanned_chunks > max_chunks_cap then break end
    scan_chunk(ch.x, ch.y)
  end
end

table.sort(top_chunks, function(a, b) return a.pollution > b.pollution end)
if #top_chunks > top_n then
  local trimmed = {}
  for i = 1, top_n do trimmed[i] = top_chunks[i] end
  top_chunks = trimmed
end

local total_surface_poll = 0
pcall(function() total_surface_poll = surface.get_total_pollution() or 0 end)

-- Pollution production/absorption statistics (Factorio 2.0/2.1 game.get_pollution_statistics)
local emissions = {}
local absorptions = {}
local total_emit_1m = 0
local total_absorb_1m = 0
local spawner_absorb_1m = 0
pcall(function()
  local ps = game.get_pollution_statistics(surface)
  if ps then
    for name, _ in pairs(ps.input_counts or {}) do
      local rate = (ps.get_flow_count({ name = name, category = "input", precision_index = precision, count = false }) or 0) * 3600
      if rate > 0.05 then
        total_emit_1m = total_emit_1m + rate
        emissions[#emissions + 1] = { name = name, per_min = MCP.round(rate, 1) }
      end
    end
    for name, _ in pairs(ps.output_counts or {}) do
      local rate = (ps.get_flow_count({ name = name, category = "output", precision_index = precision, count = false }) or 0) * 3600
      if rate > 0.05 then
        total_absorb_1m = total_absorb_1m + rate
        absorptions[#absorptions + 1] = { name = name, per_min = MCP.round(rate, 1) }
        if tostring(name):find("spawner") or tostring(name):find("nest") then
          spawner_absorb_1m = spawner_absorb_1m + rate
        end
      end
    end
  end
end)
table.sort(emissions, function(a, b) return a.per_min > b.per_min end)
table.sort(absorptions, function(a, b) return a.per_min > b.per_min end)
if #emissions > 12 then
  local t = {}
  for i = 1, 12 do t[i] = emissions[i] end
  emissions = t
end
if #absorptions > 12 then
  local t = {}
  for i = 1, 12 do t[i] = absorptions[i] end
  absorptions = t
end

-- Enemy evolution breakdown on this surface
local evolution = nil
pcall(function()
  local ef = game.forces["enemy"]
  if ef then
    local tot = ef.get_evolution_factor(surface)
    local by_t = ef.get_evolution_factor_by_time(surface)
    local by_p = ef.get_evolution_factor_by_pollution(surface)
    local by_k = ef.get_evolution_factor_by_killing_spawners(surface)
    evolution = {
      total = MCP.round(tot, 4),
      percent = MCP.round(tot * 100, 2),
      by_time = MCP.round(by_t, 4),
      by_pollution = MCP.round(by_p, 4),
      by_spawner_kills = MCP.round(by_k, 4),
    }
  end
end)

-- Scan charted enemy spawners and rank threats relative to active pollution cloud
local spawner_flt = { type = "unit-spawner" }
if area then spawner_flt.area = area end
local spawners = surface.find_entities_filtered(spawner_flt)
local charted_spawners_total = 0
local in_cloud_count = 0
local near_cloud_count = 0
local threatened = {}
for i = 1, #spawners do
  local sp = spawners[i]
  if sp.valid and sp.force ~= force and (not fair or MCP.can_see(surface, force, sp)) then
    charted_spawners_total = charted_spawners_total + 1
    local pos = sp.position
    local scx, scy = math.floor(pos.x / 32), math.floor(pos.y / 32)
    local local_p = surface.get_pollution(pos) or 0
    local in_cloud = (local_p >= 1.0)
    local min_cdist = in_cloud and 0 or nil
    local max_near_p = local_p
    for dx = -margin_chunks, margin_chunks do
      local col = polluted_grid[scx + dx]
      if col then
        for dy = -margin_chunks, margin_chunks do
          local cp = col[scy + dy]
          if cp and cp >= 1.0 then
            local cd = math.max(math.abs(dx), math.abs(dy))
            if min_cdist == nil or cd < min_cdist then min_cdist = cd end
            if cp > max_near_p then max_near_p = cp end
          end
        end
      end
    end
    if in_cloud then
      in_cloud_count = in_cloud_count + 1
    elseif min_cdist ~= nil then
      near_cloud_count = near_cloud_count + 1
    end
    if in_cloud or min_cdist ~= nil then
      local level = in_cloud and "active_raid_risk" or (min_cdist <= 1 and "imminent" or "approaching")
      threatened[#threatened + 1] = {
        name = sp.name,
        unit_number = sp.unit_number,
        position = MCP.P(pos),
        chunk = { x = scx, y = scy },
        threat_level = level,
        in_pollution_cloud = in_cloud,
        chunk_pollution = MCP.round(local_p, 1),
        nearest_polluted_chunk_dist = min_cdist,
        max_nearby_pollution = MCP.round(max_near_p, 1),
        health = sp.health and MCP.round(sp.health, 0) or nil,
      }
    end
  end
end

table.sort(threatened, function(a, b)
  if a.in_pollution_cloud ~= b.in_pollution_cloud then return a.in_pollution_cloud end
  if a.chunk_pollution ~= b.chunk_pollution then return a.chunk_pollution > b.chunk_pollution end
  local da, db = a.nearest_polluted_chunk_dist or 99, b.nearest_polluted_chunk_dist or 99
  if da ~= db then return da < db end
  return a.max_nearby_pollution > b.max_nearby_pollution
end)
if #threatened > spawner_limit then
  local t = {}
  for i = 1, spawner_limit do t[i] = threatened[i] end
  threatened = t
end

if args._stream_fx and #threatened > 0 then
  pcall(function()
    for i = 1, math.min(#threatened, 6) do
      local th = threatened[i]
      local col = th.in_pollution_cloud and { r = 1.0, g = 0.25, b = 0.22, a = 0.95 } or { r = 1.0, g = 0.65, b = 0.20, a = 0.90 }
      local lbl = th.in_pollution_cloud and "[AI] 污染触巢告警" or "[AI] 污染逼近虫巢"
      MCP.fx_circle(surface, force, th.position, 2.5, lbl, col, 300)
    end
  end)
end

-- Cross-reference own-force active combat alerts (entity_under_attack / entity_destroyed) so
-- audit_pollution NEVER claims "no threatened spawners" while biters from uncharted/edge nests are actively attacking!
local active_attack_count = 0
local active_destroyed_count = 0
local attack_zones = {}
pcall(function()
  local p = nil
  for _, pl in pairs(game.connected_players) do
    if pl.valid and pl.force == force then p = pl break end
  end
  if not p then
    for _, pl in pairs(game.players) do
      if pl.valid and pl.force == force then p = pl break end
    end
  end
  if p then
    local raw = p.get_alerts({ surface = surface })
    local by_type = raw and raw[surface.index]
    if by_type then
      local function collect(atype, is_dest)
        for _, al in ipairs(by_type[atype] or {}) do
          if is_dest then active_destroyed_count = active_destroyed_count + 1 else active_attack_count = active_attack_count + 1 end
          if al.position and #attack_zones < 6 then
            local dup = false
            for _, z in ipairs(attack_zones) do
              local dx, dy = z.position.x - al.position.x, z.position.y - al.position.y
              if dx * dx + dy * dy <= 256 then
                z.count = z.count + 1
                dup = true
                break
              end
            end
            if not dup then
              attack_zones[#attack_zones + 1] = {
                kind = is_dest and "entity_destroyed" or "entity_under_attack",
                position = MCP.P(al.position),
                count = 1,
              }
            end
          end
        end
      end
      if defines.alert_type.entity_destroyed then collect(defines.alert_type.entity_destroyed, true) end
      if defines.alert_type.entity_under_attack then collect(defines.alert_type.entity_under_attack, false) end
    end
  end
end)

local uncharted_absorbing = (spawner_absorb_1m > 0.5 and in_cloud_count == 0)
local uncharted_attack_suspected = ((active_destroyed_count > 0 or active_attack_count > 0) and in_cloud_count == 0)
local radar_recommendation = nil
local hint = nil
if active_destroyed_count > 0 or active_attack_count > 0 then
  local z1 = attack_zones[1]
  local ztxt = z1 and string.format(" near (%.0f, %.0f)", z1.position.x, z1.position.y) or ""
  if uncharted_attack_suspected and z1 then
    radar_recommendation = string.format(
      "Place a radar near (%.0f, %.0f) to reveal uncharted spawners sending raids into this perimeter.",
      z1.position.x, z1.position.y
    )
  end
  local unch_tail = uncharted_attack_suspected
    and " (uncharted outer nest(s) raiding — place perimeter radar toward attack zone!)"
    or ""
  hint = string.format(
    "ACTIVE BITER ATTACK IN PROGRESS: %d destroyed / %d under-attack alert(s)%s (charted spawners in cloud=%d, spawner pollution absorption=%.1f/m)%s — reinforce turrets/ammo immediately and DO NOT send unguarded construction bots into the killzone!",
    active_destroyed_count, active_attack_count, ztxt, in_cloud_count, spawner_absorb_1m, unch_tail
  )
elseif in_cloud_count > 0 then
  local t1 = threatened[1]
  hint = string.format(
    "ACTIVE RAID RISK: %d charted spawner(s) are INSIDE the pollution cloud (worst at (%.0f, %.0f), chunk pollution %.1f; spawner absorption %.1f/m) — fortify nearest defense perimeter or clear nests proactively.",
    in_cloud_count, t1.position.x, t1.position.y, t1.chunk_pollution, spawner_absorb_1m
  )
elseif uncharted_absorbing then
  hint = string.format(
    "POLLUTION REACHING UNCHARTED NESTS: spawners are absorbing %.1f/m pollution outside currently charted chunks — place radars along your perimeter to reveal encroaching nests before raids hit.",
    spawner_absorb_1m
  )
elseif near_cloud_count > 0 then
  local t1 = threatened[1]
  hint = string.format(
    "POLLUTION APPROACHING: %d charted spawner(s) within %d chunk(s) of active pollution cloud (nearest at (%.0f, %.0f)) — prepare turrets/walls facing that direction.",
    near_cloud_count, margin_chunks, t1.position.x, t1.position.y
  )
end

return {
  surface = surface.name,
  force = force.name,
  pollutant_type = pollutant_type,
  window = prec_name,
  total_surface_pollution = MCP.round(total_surface_poll, 1),
  charted_pollution_sum = MCP.round(charted_poll_sum, 1),
  charted_chunks_scanned = charted_chunks,
  polluted_chunks_count = polluted_chunks,
  max_chunk_pollution = MCP.round(max_chunk_poll, 1),
  cloud_bounds = cloud_x0 and {
    left_top = { x = cloud_x0, y = cloud_y0 },
    right_bottom = { x = cloud_x1, y = cloud_y1 },
  } or nil,
  top_polluted_chunks = MCP.arr(top_chunks),
  statistics = {
    total_emission_per_min = MCP.round(total_emit_1m, 1),
    total_absorption_per_min = MCP.round(total_absorb_1m, 1),
    net_per_min = MCP.round(total_emit_1m - total_absorb_1m, 1),
    spawner_absorption_per_min = MCP.round(spawner_absorb_1m, 1),
    emissions = MCP.arr(emissions),
    absorptions = MCP.arr(absorptions),
  },
  evolution = evolution,
  charted_spawners_total = charted_spawners_total,
  spawners_in_cloud_count = in_cloud_count,
  spawners_near_cloud_count = near_cloud_count,
  uncharted_spawners_absorbing_pollution = uncharted_absorbing,
  uncharted_attack_suspected = uncharted_attack_suspected or nil,
  radar_recommendation = radar_recommendation,
  active_attack_alerts_count = active_attack_count + active_destroyed_count,
  active_destroyed_alerts_count = active_destroyed_count,
  active_attack_zones = (#attack_zones > 0) and MCP.arr(attack_zones) or nil,
  threat_margin_chunks = margin_chunks,
  threatened_spawners = MCP.arr(threatened),
  hint = hint,
}
