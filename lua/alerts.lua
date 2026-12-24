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
local missing_items = {}
local missing_items_total = 0
local total = 0

for surface_index, by_type in pairs(raw or {}) do
  local surf = game.surfaces[surface_index]
  local sname = surf and surf.name or tostring(surface_index)
  for atype, list in pairs(by_type or {}) do
    local tname = type_names[atype] or tostring(atype)
    for _, al in pairs(list or {}) do
      total = total + 1
      counts[tname] = (counts[tname] or 0) + 1
      if tname == "no_material_for_construction" and al.target and al.target.valid then
        pcall(function()
          local item_name = nil
          if al.target.type == "entity-ghost" then
            local gproto = al.target.ghost_prototype
            if gproto and gproto.items_to_place_this and gproto.items_to_place_this[1] then
              item_name = gproto.items_to_place_this[1].name
            end
            item_name = item_name or al.target.ghost_name
          elseif al.target.type == "tile-ghost" then
            local gproto = al.target.ghost_prototype
            if gproto and gproto.items_to_place_this and gproto.items_to_place_this[1] then
              item_name = gproto.items_to_place_this[1].name
            end
            item_name = item_name or al.target.ghost_name
          end
          if item_name then
            missing_items[item_name] = (missing_items[item_name] or 0) + 1
            missing_items_total = missing_items_total + 1
          end
        end)
      end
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
          if al.target.type == "entity-ghost" or al.target.type == "tile-ghost" then
            pcall(function() entry.ghost_name = al.target.ghost_name end)
          end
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
  missing_items = (missing_items_total > 0) and missing_items or nil,
  missing_items_total = (missing_items_total > 0) and missing_items_total or nil,
  alerts = MCP.arr(out),
}
