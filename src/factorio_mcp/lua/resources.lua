-- resources: resource patches in an area, clustered into connected patches
local surface = MCP.surface(args)
local area = MCP.area(args, args.radius or 64)
local filter = { area = area, type = "resource" }
if args.name then filter.name = args.name end
local ents = surface.find_entities_filtered(filter)
local totals = {}
-- union-find over resource tiles of the same name (8-neighbourhood, gap tolerance)
local gap = args.gap or 2
local cells = {}
local parent = {}
local function key(n, x, y) return n .. "|" .. x .. "|" .. y end
local function find(k) while parent[k] ~= k do parent[k] = parent[parent[k]] k = parent[k] end return k end
local function union(a, b) a, b = find(a), find(b) if a ~= b then parent[a] = b end end
for _, e in pairs(ents) do
  local x, y = math.floor(e.position.x), math.floor(e.position.y)
  local k = key(e.name, x, y)
  cells[k] = { name = e.name, x = x, y = y, amount = e.amount }
  parent[k] = k
  local t = totals[e.name] or { name = e.name, tiles = 0, amount = 0 }
  t.tiles = t.tiles + 1
  t.amount = t.amount + e.amount
  totals[e.name] = t
end
for k, c in pairs(cells) do
  for dx = -gap, gap do
    for dy = -gap, gap do
      if dx ~= 0 or dy ~= 0 then
        local nk = key(c.name, c.x + dx, c.y + dy)
        if cells[nk] then union(k, nk) end
      end
    end
  end
end
local patches = {}
for k, c in pairs(cells) do
  local root = find(k)
  local p = patches[root]
  if not p then
    p = { name = c.name, tiles = 0, amount = 0, left = c.x, top = c.y, right = c.x, bottom = c.y, sx = 0, sy = 0 }
    patches[root] = p
  end
  p.tiles = p.tiles + 1
  p.amount = p.amount + c.amount
  p.sx = p.sx + c.x
  p.sy = p.sy + c.y
  if c.x < p.left then p.left = c.x end
  if c.y < p.top then p.top = c.y end
  if c.x > p.right then p.right = c.x end
  if c.y > p.bottom then p.bottom = c.y end
end
local list = {}
for _, p in pairs(patches) do
  list[#list + 1] = {
    name = p.name, tiles = p.tiles, amount = p.amount,
    center = { x = MCP.round(p.sx / p.tiles + 0.5, 1), y = MCP.round(p.sy / p.tiles + 0.5, 1) },
    area = { left_top = { x = p.left, y = p.top }, right_bottom = { x = p.right + 1, y = p.bottom + 1 } },
  }
end
table.sort(list, function(a, b) return a.amount > b.amount end)
local max = args.limit or 50
local trimmed = {}
for i = 1, math.min(#list, max) do trimmed[i] = list[i] end
local tl = {}
for _, t in pairs(totals) do tl[#tl + 1] = t end
table.sort(tl, function(a, b) return a.amount > b.amount end)
return { surface = surface.name, area = { left_top = { x = area[1][1], y = area[1][2] }, right_bottom = { x = area[2][1], y = area[2][2] } }, totals = tl, patch_count = #list, patches = trimmed }
