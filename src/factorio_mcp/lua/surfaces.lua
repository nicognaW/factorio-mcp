-- surfaces: details for every surface (planets, platforms)
local out = {}
for _, s in pairs(game.surfaces) do
  local e = { index = s.index, name = s.name, daytime = MCP.round(s.daytime, 3), darkness = MCP.round(s.darkness, 3), always_day = s.always_day }
  pcall(function() if s.planet then e.planet = s.planet.name end end)
  pcall(function() if s.platform then e.platform = { name = s.platform.name, state = MCP.rev(defines.space_platform_state)[s.platform.state], force = s.platform.force.name, space_location = s.platform.space_location and s.platform.space_location.name } end end)
  pcall(function() e.map_gen = { seed = s.map_gen_settings.seed, width = s.map_gen_settings.width, height = s.map_gen_settings.height } end)
  pcall(function() e.wind_speed = MCP.round(s.wind_speed, 4) end)
  pcall(function() e.pollution_total = MCP.round(s.get_total_pollution(), 1) end)
  if args.count_chunks then
    local n = 0
    for _ in s.get_chunks() do n = n + 1 end
    e.generated_chunks = n
  end
  if args.count_entities then
    e.entity_count = s.count_entities_filtered({ force = args.force or "player" })
  end
  out[#out + 1] = e
end
return out
