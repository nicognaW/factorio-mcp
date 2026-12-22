-- map_ascii: character grid of an area (tiles, resources, entities) for spatial reasoning
local surface = MCP.surface(args)
local area = MCP.area(args, args.radius or 16)
local x0, y0 = math.floor(area[1][1]), math.floor(area[1][2])
local x1, y1 = math.ceil(area[2][1]), math.ceil(area[2][2])
local w, h = x1 - x0, y1 - y0
local maxc = args.max_cells or 10000
if w * h > maxc then MCP.err(string.format("area %dx%d too large (max %d cells); use a smaller radius", w, h, maxc)) end
local grid = {}
for y = 1, h do
  local row = {}
  for x = 1, w do row[x] = "." end
  grid[y] = row
end
local legend = {}
local used = {}
local function sym_for(name, preferred)
  if legend[name] then return legend[name] end
  local cands = preferred or ""
  for i = 1, #cands do
    local c = cands:sub(i, i)
    if not used[c] then used[c] = name legend[name] = c return c end
  end
  local pool = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789#$%&*+=?@!"
  for i = 1, #pool do
    local c = pool:sub(i, i)
    if not used[c] then used[c] = name legend[name] = c return c end
  end
  return "?"
end
-- tiles: only mark non-default ground (water, concrete, void, landfill...)
for _, t in pairs(surface.find_tiles_filtered({ area = { { x0, y0 }, { x1, y1 } } })) do
  local n = t.name
  local c
  if n:find("water") then c = "~"
  elseif n:find("out%-of%-map") or n:find("empty%-space") then c = " "
  elseif args.show_floor and (n:find("concrete") or n:find("stone%-path") or n:find("refined") or n:find("foundation") or n:find("platform")) then c = "_"
  elseif n:find("lava") then c = "^"
  end
  if c then
    local gx, gy = t.position.x - x0 + 1, t.position.y - y0 + 1
    if grid[gy] and grid[gy][gx] then grid[gy][gx] = c legend["tile:" .. n] = c used[c] = true end
  end
end
-- resources: lowercase letters
local rletters = { ["iron-ore"] = "i", ["copper-ore"] = "c", ["coal"] = "k", ["stone"] = "s", ["uranium-ore"] = "u", ["crude-oil"] = "o" }
for _, e in pairs(surface.find_entities_filtered({ area = area, type = "resource" })) do
  local c = rletters[e.name]
  if not c then c = sym_for("resource:" .. e.name, "abdefghjlmnpqrtvwxyz") end
  legend["resource:" .. e.name] = c
  used[c] = true
  local gx, gy = math.floor(e.position.x) - x0 + 1, math.floor(e.position.y) - y0 + 1
  if grid[gy] and grid[gy][gx] then grid[gy][gx] = c end
end
if args.trees ~= false then
  for _, e in pairs(surface.find_entities_filtered({ area = area, type = { "tree", "simple-entity", "cliff" } })) do
    local gx, gy = math.floor(e.position.x) - x0 + 1, math.floor(e.position.y) - y0 + 1
    local c = e.type == "tree" and "t" or (e.type == "cliff" and "|" or "r")
    if grid[gy] and grid[gy][gx] and grid[gy][gx] == "." then grid[gy][gx] = c end
    legend[e.type == "tree" and "tree" or (e.type == "cliff" and "cliff" or "rock")] = c
  end
end
local arrows = { [defines.direction.north] = "^", [defines.direction.east] = ">", [defines.direction.south] = "v", [defines.direction.west] = "<" }
local skip = { resource = true, tree = true, ["simple-entity"] = true, cliff = true, corpse = true, ["item-entity"] = true, fish = true, ["character-corpse"] = true }
local ents = surface.find_entities_filtered({ area = area })
for _, e in pairs(ents) do
  if not skip[e.type] then
    local name = e.type == "entity-ghost" and ("ghost:" .. e.ghost_name) or e.name
    local c
    if (e.type == "transport-belt" or e.type == "inserter") and arrows[e.direction] then
      c = arrows[e.direction]
      legend["(belt/inserter facing)"] = "^>v<"
    elseif e.type == "character" then
      c = "@"
      legend["character"] = "@"
    else
      c = sym_for(name)
    end
    local bb = e.bounding_box
    local ex0, ey0 = math.floor(bb.left_top.x + 0.01), math.floor(bb.left_top.y + 0.01)
    local ex1, ey1 = math.ceil(bb.right_bottom.x - 0.01) - 1, math.ceil(bb.right_bottom.y - 0.01) - 1
    for yy = ey0, ey1 do
      for xx = ex0, ex1 do
        local gx, gy = xx - x0 + 1, yy - y0 + 1
        if grid[gy] and grid[gy][gx] then grid[gy][gx] = c end
      end
    end
  end
end
local lines = {}
for y = 1, h do lines[y] = table.concat(grid[y]) end
local leg = {}
for name, c in pairs(legend) do leg[#leg + 1] = c .. " = " .. name end
table.sort(leg)
leg[#leg + 1] = ". = empty ground"
return { surface = surface.name, origin = { x = x0, y = y0 }, width = w, height = h, note = "row 1 = y " .. y0 .. ", column 1 = x " .. x0 .. "; each char is one tile", map = table.concat(lines, "\n"), legend = leg }
