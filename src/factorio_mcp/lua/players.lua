-- players: list players with position, state and (optionally) inventory
local controllers = MCP.rev(defines.controllers)
local out = {}
for _, p in pairs(game.players) do
  if args.player == nil or p.name == args.player or tostring(p.index) == tostring(args.player) then
    local e = { index = p.index, name = p.name, connected = p.connected, admin = p.admin, force = p.force.name }
    pcall(function() e.surface = p.surface.name end)
    pcall(function() e.position = MCP.P(p.position) end)
    pcall(function() e.controller = controllers[p.controller_type] end)
    pcall(function() e.afk_ticks = p.afk_time end)
    pcall(function() e.online_ticks = p.online_time end)
    pcall(function() if p.character then e.character = { health = p.character.health, valid = p.character.valid } end end)
    pcall(function() if p.selected then e.selected = MCP.S(p.selected) end end)
    pcall(function()
      local cs = p.cursor_stack
      if cs and cs.valid_for_read then e.cursor = { name = cs.name, count = cs.count } end
      if p.cursor_record then e.cursor_record = { type = p.cursor_record.type, label = p.cursor_record.label } end
    end)
    if args.inventory then
      pcall(function() e.inventory = MCP.contents(p.get_main_inventory()) end)
    end
    out[#out + 1] = e
  end
end
return out
