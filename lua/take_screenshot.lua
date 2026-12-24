-- Request a client-rendered screenshot.
if args.player == nil and args.by_player ~= nil then
  args.player = args.by_player
end
local p = MCP.player(args)
if not p.connected then
  MCP.err("player " .. p.name .. " is not connected (take_screenshot requires a connected rendering client)")
end
local surf = args.surface and MCP.surface(args) or p.surface
local tx, ty = tonumber(args.x), tonumber(args.y)
if (tx == nil or ty == nil) and type(args.position) == "table" then
  tx = tonumber(args.position.x or args.position[1])
  ty = tonumber(args.position.y or args.position[2])
end
local pos = (tx ~= nil and ty ~= nil) and { x = tx, y = ty } or nil
local daytime = args.daytime
if args._fair_play then
  if pos and not MCP.is_charted(surf, p.force, pos.x, pos.y) then
    MCP.err("target coordinates are in unexplored territory (fair-play mode)")
  end
  -- Do not override night into noon in fair-play mode.
  daytime = nil
end
local w = math.max(64, math.min(4096, math.floor(tonumber(args.width) or 1280)))
local h = math.max(64, math.min(4096, math.floor(tonumber(args.height) or 720)))
local zoom = math.max(0.1, math.min(4.0, tonumber(args.zoom) or 0.5))
local show_gui = (args.show_gui == true)
local show_entity_info = (args.show_entity_info ~= false)
game.take_screenshot({
  player = p,
  by_player = p,
  surface = args.surface and surf or nil,
  position = pos,
  resolution = { w, h },
  zoom = zoom,
  path = args.path,
  show_gui = show_gui,
  show_entity_info = show_entity_info,
  daytime = daytime,
  hide_clouds = not args._fair_play,
  force_render = true,
})
return {
  requested = args.path,
  player = p.name,
  surface = surf.name,
  position = pos or MCP.P(p.position),
  resolution = MCP.arr({ w, h }),
  zoom = zoom,
  show_gui = show_gui,
  show_entity_info = show_entity_info,
}
