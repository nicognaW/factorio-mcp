-- server_info: overview of the running game
local r = {}
r.game_version = helpers.game_version
r.tick = game.tick
r.ticks_played = game.ticks_played
r.tick_paused = game.tick_paused
r.speed = game.speed
r.play_time = string.format("%dh%02dm", math.floor(game.ticks_played / 216000), math.floor(game.ticks_played / 3600) % 60)
r.mods = script.active_mods
pcall(function() r.level = { level_name = script.level.level_name, mod_name = script.level.mod_name, campaign_name = script.level.campaign_name, is_simulation = script.level.is_simulation, is_tutorial = script.level.is_tutorial } end)
r.players = {}
for _, p in pairs(game.players) do
  r.players[#r.players + 1] = { index = p.index, name = p.name, connected = p.connected, admin = p.admin, force = p.force.name, surface = p.surface and p.surface.name }
end
r.surfaces = {}
for _, s in pairs(game.surfaces) do
  local e = { index = s.index, name = s.name }
  pcall(function() if s.planet then e.planet = s.planet.name end end)
  pcall(function() if s.platform then e.platform = s.platform.name end end)
  r.surfaces[#r.surfaces + 1] = e
end
r.forces = {}
for name, f in pairs(game.forces) do
  if #f.players > 0 or name == "player" then
    local cr = f.current_research
    r.forces[#r.forces + 1] = { name = name, players = #f.players, current_research = cr and cr.name, research_progress = MCP.round(f.research_progress, 3) }
  end
end
r.remote_interfaces = {}
for name, _ in pairs(remote.interfaces) do r.remote_interfaces[#r.remote_interfaces + 1] = name end
table.sort(r.remote_interfaces)
return r
