-- Read active Factorio alerts for a player (missing materials, attacks, turrets, trains, custom).
local p = nil
if args.player ~= nil then
  p = MCP.player(args)
else
  for _, pl in pairs(game.connected_players) do p = pl; break end
  if not p then
    for _, pl in pairs(game.players) do p = pl; break end
  end
end
if not p then
  return { player = nil, total = 0, alerts = MCP.arr({}), note = "no players in save (alerts are per-player)" }
end

local type_names = {}
for k, v in pairs(defines.alert_type) do type_names[v] = k end

local raw = p.get_alerts({})
local limit = args.limit or 50
local out = {}
local counts = {}
local total = 0

for surface_index, by_type in pairs(raw or {}) do
  local surf = game.surfaces[surface_index]
  local sname = surf and surf.name or tostring(surface_index)
  for atype, list in pairs(by_type or {}) do
    local tname = type_names[atype] or tostring(atype)
    for _, al in pairs(list or {}) do
      total = total + 1
      counts[tname] = (counts[tname] or 0) + 1
      if #out < limit then
        local entry = {
          surface = sname,
          type = tname,
          tick = al.tick,
          position = al.position and MCP.P(al.position) or nil,
          message = al.message,
        }
        if al.target and al.target.valid then
          entry.entity = al.target.name
          entry.unit_number = al.target.unit_number
        end
        if al.icon then
          entry.icon = al.icon.name
        end
        out[#out + 1] = entry
      end
    end
  end
end

return {
  player = p.name,
  total = total,
  by_type = counts,
  alerts = MCP.arr(out),
}
