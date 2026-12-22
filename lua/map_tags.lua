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
elseif action == "add" then
  if args.x == nil or args.y == nil then MCP.err("x and y coordinates are required to add a map tag") end
  local spec = { position = { x = args.x, y = args.y }, text = args.text or "" }
  if args.icon and args.icon ~= "" then
    local ty, nm = args.icon:match("^([^:]+):(.+)$")
    if ty and nm then
      spec.icon = { type = ty, name = nm }
    else
      spec.icon = { type = "item", name = args.icon }
    end
  end
  -- Ensure the chunk is charted so add_chart_tag succeeds
  f.chart(s, { { args.x - 16, args.y - 16 }, { args.x + 16, args.y + 16 } })
  local tag = f.add_chart_tag(s, spec)
  if not tag then MCP.err("failed to add chart tag (is the chunk generated and charted?)") end
  return { added = fmt_tag(tag) }
elseif action == "delete" then
  local tags = f.find_chart_tags(s)
  local removed = 0
  for _, t in pairs(tags) do
    local match = false
    if args.tag_number ~= nil and t.tag_number == args.tag_number then
      match = true
    elseif args.text ~= nil and t.text == args.text then
      match = true
    end
    if match then
      t.destroy()
      removed = removed + 1
    end
  end
  return { surface = s.name, removed = removed }
else
  MCP.err("unknown map_tags action: " .. tostring(action))
end
