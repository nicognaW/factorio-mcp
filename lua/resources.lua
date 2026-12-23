-- resources: resource patches in an area, clustered into connected patches
-- Uses zero-string numeric row-run clustering so 40k+ ore tiles finish in ~0.05-0.3s.
local surface = MCP.surface(args)
local force = MCP.force(args)
local fair = args._fair_play == true
local area = MCP.area(args, args.radius or 64)
local gap = args.gap or 2
local by_name = {}
local totals = {}
local skipped_uncharted = 0
local is_tile_resource = false

-- Support fluid/water tile queries such as find_resources(name="water") (strictly charted tiles only!)
local tile_filter_names = nil
if type(args.name) == "string" and args.name ~= "" and not (prototypes and prototypes.entity and prototypes.entity[args.name]) then
  if args.name == "water" then
    tile_filter_names = {}
    for _, tn in ipairs({ "water", "deepwater", "water-shallow", "water-mud", "water-green", "deepwater-green" }) do
      if prototypes and prototypes.tile and prototypes.tile[tn] then
        tile_filter_names[#tile_filter_names + 1] = tn
      end
    end
  elseif prototypes and prototypes.tile and prototypes.tile[args.name] then
    tile_filter_names = { args.name }
  end
end

if tile_filter_names and #tile_filter_names > 0 then
  is_tile_resource = true
  local tiles = surface.find_tiles_filtered({ area = area, name = tile_filter_names })
  local step = (#tiles > 8000) and math.ceil(#tiles / 8000) or 1
  if step > 1 and gap < step then gap = step end
  local bucket = args.name
  for i = 1, #tiles, step do
    local tile = tiles[i]
    local pos = tile.position
    if fair and not MCP.is_charted(surface, force, pos.x, pos.y) then
      skipped_uncharted = skipped_uncharted + step
    else
      local x, y = math.floor(pos.x), math.floor(pos.y)
      local t = totals[bucket]
      if not t then t = { name = bucket, tiles = 0, amount = 0 } totals[bucket] = t end
      t.tiles = t.tiles + step
      t.amount = t.amount + step
      local grp = by_name[bucket]
      if not grp then grp = { grid = {}, xs = {}, ys = {}, amts = {}, count = 0 } by_name[bucket] = grp end
      local col = grp.grid[x]
      if not col then col = {} grp.grid[x] = col end
      local idx = col[y]
      if idx then
        grp.amts[idx] = grp.amts[idx] + step
      else
        local c = grp.count + 1
        grp.count = c
        col[y] = c
        grp.xs[c] = x
        grp.ys[c] = y
        grp.amts[c] = step
      end
    end
  end
else
  local filter = { area = area, type = "resource" }
  if args.name then filter.name = args.name end
  local ents = surface.find_entities_filtered(filter)
  for i = 1, #ents do
    local e = ents[i]
    local pos = e.position
    if fair and not MCP.is_charted(surface, force, pos.x, pos.y) then
      skipped_uncharted = skipped_uncharted + 1
    else
      local n = e.name
      local x, y = math.floor(pos.x), math.floor(pos.y)
      local amt = e.amount
      local t = totals[n]
      if not t then t = { name = n, tiles = 0, amount = 0 } totals[n] = t end
      t.tiles = t.tiles + 1
      t.amount = t.amount + amt
      local grp = by_name[n]
      if not grp then grp = { grid = {}, xs = {}, ys = {}, amts = {}, count = 0 } by_name[n] = grp end
      local col = grp.grid[x]
      if not col then col = {} grp.grid[x] = col end
      local idx = col[y]
      if idx then
        grp.amts[idx] = grp.amts[idx] + amt
      else
        local c = grp.count + 1
        grp.count = c
        col[y] = c
        grp.xs[c] = x
        grp.ys[c] = y
        grp.amts[c] = amt
      end
    end
  end
end

local list = {}
for n, grp in pairs(by_name) do
  local count = grp.count
  local xs, ys, amts, grid = grp.xs, grp.ys, grp.amts, grp.grid
  local parent = {}
  for i = 1, count do parent[i] = i end
  local function find(a)
    local r = a
    while parent[r] ~= r do r = parent[r] end
    while parent[a] ~= r do local nxt = parent[a] parent[a] = r a = nxt end
    return r
  end
  for i = 1, count do
    local x, y = xs[i], ys[i]
    for dx = 0, gap do
      local col = grid[x + dx]
      if col then
        local dy0 = (dx == 0) and 1 or -gap
        for dy = dy0, gap do
          local j = col[y + dy]
          if j then
            local ri, rj = find(i), find(j)
            if ri ~= rj then parent[rj] = ri end
          end
        end
      end
    end
  end
  local patches = {}
  for i = 1, count do
    local r = find(i)
    local p = patches[r]
    local x, y, a = xs[i], ys[i], amts[i]
    if not p then
      p = { name = n, tiles = 1, amount = a, left = x, top = y, right = x, bottom = y, sx = x, sy = y }
      patches[r] = p
    else
      p.tiles = p.tiles + 1
      p.amount = p.amount + a
      p.sx = p.sx + x
      p.sy = p.sy + y
      if x < p.left then p.left = x end
      if y < p.top then p.top = y end
      if x > p.right then p.right = x end
      if y > p.bottom then p.bottom = y end
    end
  end
  local ref_x = (area[1][1] + area[2][1]) * 0.5
  local ref_y = (area[1][2] + area[2][2]) * 0.5
  for _, p in pairs(patches) do
    local cx = MCP.round(p.sx / p.tiles + 0.5, 1)
    local cy = MCP.round(p.sy / p.tiles + 0.5, 1)
    list[#list + 1] = {
      name = p.name, tiles = p.tiles, amount = p.amount,
      center = { x = cx, y = cy },
      distance = MCP.round(math.sqrt((cx - ref_x)^2 + (cy - ref_y)^2), 1),
      area = { left_top = { x = p.left, y = p.top }, right_bottom = { x = p.right + 1, y = p.bottom + 1 } },
    }
  end
end
table.sort(list, function(a, b) return a.amount > b.amount end)
if args._stream_fx then
  local lt, rb = area.left_top or area[1], area.right_bottom or area[2]
  local aw = math.abs((rb.x or rb[1]) - (lt.x or lt[1]))
  local ah = math.abs((rb.y or rb[2]) - (lt.y or lt[2]))
  if aw <= 64 and ah <= 64 then
    MCP.fx_area(surface, force, area, "[AI] 矿脉勘探范围", { r = 0.35, g = 0.85, b = 1.0, a = 0.90 }, 240)
  end
  local function fmt_amt(v)
    if v >= 1000000 then return string.format("%.1fM", v / 1000000) end
    if v >= 1000 then return string.format("%.0fk", v / 1000) end
    return tostring(v)
  end
  for i = 1, math.min(#list, 6) do
    local p = list[i]
    MCP.fx_area(surface, force, p.area, string.format("[AI] %s (%s)", MCP.cn_name(p.name), fmt_amt(p.amount)), { r = 1.0, g = 0.78, b = 0.22, a = 0.92 }, 360)
  end
end
local max = args.limit or 50
local trimmed = {}
for i = 1, math.min(#list, max) do trimmed[i] = list[i] end
local tl = {}
for _, t in pairs(totals) do tl[#tl + 1] = t end
table.sort(tl, function(a, b) return a.amount > b.amount end)
return {
  surface = surface.name,
  area = { left_top = { x = area[1][1], y = area[1][2] }, right_bottom = { x = area[2][1], y = area[2][2] } },
  tile_resource = is_tile_resource or nil,
  totals = MCP.arr(tl),
  patch_count = #list,
  patches = MCP.arr(trimmed),
  uncharted_tiles_hidden = (skipped_uncharted > 0) and skipped_uncharted or nil,
}
