-- surfaces: details for every surface (planets, platforms)
local pstates = MCP.rev(defines.space_platform_state)
local force = args.count_entities and MCP.force(args) or nil
local out = {}
for _, s in pairs(game.surfaces) do
  local e = {
    index = s.index,
    name = s.name,
    daytime = MCP.round(s.daytime, 3),
    darkness = MCP.round(s.darkness, 3),
    always_day = s.always_day,
    has_global_electric_network = s.has_global_electric_network or nil,
  }
  pcall(function() if s.planet then e.planet = s.planet.name end end)
  pcall(function()
    if s.platform then
      local pl = s.platform
      e.platform = {
        name = pl.name,
        state = pstates[pl.state],
        force = pl.force.name,
        space_location = pl.space_location and pl.space_location.name or nil,
        speed = MCP.round(pl.speed, 2),
        weight = pl.weight,
        paused = pl.paused,
      }
    end
  end)
  pcall(function() e.map_gen = { seed = s.map_gen_settings.seed, width = s.map_gen_settings.width, height = s.map_gen_settings.height } end)
  pcall(function() e.wind_speed = MCP.round(s.wind_speed, 4) end)
  pcall(function() e.pollution_total = MCP.round(s.get_total_pollution(), 1) end)
  if args.count_chunks then
    local gen, tot = 0, 0
    for c in s.get_chunks() do
      tot = tot + 1
      if s.is_chunk_generated(c) then gen = gen + 1 end
    end
    e.generated_chunks = gen
    e.total_chunks = tot
  end
  if args.count_entities then
    e.entity_count = s.count_entities_filtered({ force = force })
  end
  out[#out + 1] = e
end
return MCP.arr(out)
