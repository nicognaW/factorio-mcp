-- List, add, or delete map chart tags on a surface.
local s = MCP.surface(args)
local f = MCP.force(args)
local action = args.action or "list"

local function fmt_tag(t)
  return {
    tag_number = t.tag_number,
    text = t.text,
    position = MCP.P(t.position),
    icon = t.icon and { type = t.icon.type, name = t.icon.name, quality = t.icon.quality } or nil,
    last_user = t.last_user and t.last_user.name or nil,
  }
end

if action == "list" then
  local area = MCP.area(args, nil)
  local tags = f.find_chart_tags(s, area)
  local out = {}
  local lim = args.limit or 200
  for _, t in pairs(tags) do
    if not args.query or (t.text and t.text:lower():find(args.query:lower(), 1, true)) then
      out[#out + 1] = fmt_tag(t)
      if #out >= lim then break end
    end
  end
  return { surface = s.name, count = #out, tags = MCP.arr(out) }
else
  MCP.err("map_tags only supports read-only action='list' in zero-cheat mode")
end
