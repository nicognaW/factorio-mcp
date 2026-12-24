-- map_ascii: character grid of an area (tiles, resources, entities) for spatial reasoning
local surface = MCP.surface(args)
local force = MCP.force(args)
local fair = args._fair_play == true
local area = MCP.area(args, args.radius or 16)
local x0, y0 = math.floor(area[1][1]), math.floor(area[1][2])
local x1, y1 = math.ceil(area[2][1]), math.ceil(area[2][2])
local w, h = x1 - x0, y1 - y0
local maxc = args.max_cells or 10000
local step = math.max(1, math.min(16, math.floor(tonumber(args.step) or 1)))
if w <= 0 or h <= 0 then MCP.err("empty area") end
local gw, gh = math.ceil(w / step), math.ceil(h / step)
if gw * gh > maxc then
  local max_r = math.floor(math.sqrt(maxc) / 2)
  local min_step = math.max(step + 1, math.ceil(math.sqrt((w * h) / maxc)))
  if min_step <= 16 then
    MCP.err(string.format("area %dx%d at step=%d (%d cells) too large (max %d cells); use radius <= %d, smaller area, or pass step=%d for a downsampled overview", w, h, step, gw * gh, maxc, max_r, min_step))
  else
    MCP.err(string.format("area %dx%d at step=%d (%d cells) too large (max %d cells); use radius <= %d (or smaller area)", w, h, step, gw * gh, maxc, max_r))
  end
end
if args._stream_fx and w <= 64 and h <= 64 then
  MCP.fx_area(surface, force, area, "[AI] 地图侦察", { r = 1.0, g = 0.72, b = 0.18, a = 0.92 }, 240)
end
local grid = {}
local any_fog = false
for gy = 1, gh do
  local row = {}
  local wy = y0 + (gy - 1) * step + math.floor(step * 0.5)
  for gx = 1, gw do
    local wx = x0 + (gx - 1) * step + math.floor(step * 0.5)
    if fair and not MCP.is_charted(surface, force, wx, wy) then
      row[gx] = "?"
      any_fog = true
    else
      row[gx] = "."
    end
  end
  grid[gy] = row
end
local legend = {}
if any_fog then legend["unexplored (fog of war)"] = "?" end
-- pre-reserve fixed symbols so dynamic entity/resource letters never collide with them
local used = { ["."] = true, ["~"] = true, ["!"] = true, ["_"] = true, [" "] = true, ["?"] = true, ["t"] = true, ["|"] = true, ["r"] = true, ["@"] = true, ["^"] = true, [">"] = true, ["v"] = true, ["<"] = true }
local function sym_for(name, preferred)
  if legend[name] then return legend[name] end
  local cands = preferred or ""
  for i = 1, #cands do
    local c = cands:sub(i, i)
    if not used[c] then used[c] = name legend[name] = c return c end
  end
  local pool = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789#$%&*+=?"
  for i = 1, #pool do
    local c = pool:sub(i, i)
    if not used[c] then used[c] = name legend[name] = c return c end
  end
  return "?"
end
-- tiles: only mark non-default ground (water/oceans, lava, void, optional paved floor)
local tiles = surface.find_tiles_filtered({ area = { { x0, y0 }, { x1, y1 } } })
for i = 1, #tiles do
  local t = tiles[i]
  local n = t.name
  local c
  if n:find("water") or n:find("oil%-ocean") or n:find("ammoniacal%-ocean") then c = "~"
  elseif n:find("out%-of%-map") or n:find("empty%-space") then c = " "
  elseif n:find("lava") then c = "!"
  elseif args.show_floor and (n:find("concrete") or n:find("stone%-path") or n:find("refined") or n:find("foundation") or n:find("platform")) then c = "_"
  end
  if c then
    local gx = math.floor((t.position.x - x0) / step) + 1
    local gy = math.floor((t.position.y - y0) / step) + 1
    if grid[gy] and grid[gy][gx] and grid[gy][gx] ~= "?" then grid[gy][gx] = c legend["tile:" .. n] = c end
  end
end

-- single entity scan partitioned into resources -> obstacles -> buildings
local skip = { corpse = true, ["item-entity"] = true, fish = true, ["character-corpse"] = true, ["particle-source"] = true, ["smoke-with-trigger"] = true, explosion = true, ["rail-remnants"] = true }
local resources, obstacles, buildings = {}, {}, {}
local ents = surface.find_entities_filtered({ area = area })
for i = 1, #ents do
  local e = ents[i]
  if not fair or MCP.can_see(surface, force, e) then
    local et = e.type
    if et == "resource" then
      resources[#resources + 1] = e
    elseif et == "tree" or et == "simple-entity" or et == "cliff" then
      if args.trees ~= false then obstacles[#obstacles + 1] = e end
    elseif not skip[et] then
      buildings[#buildings + 1] = e
    end
  end
end

-- resources: lowercase letters
local rletters = { ["iron-ore"] = "i", ["copper-ore"] = "c", ["coal"] = "k", ["stone"] = "s", ["uranium-ore"] = "u", ["crude-oil"] = "o" }
for _, c in pairs(rletters) do used[c] = true end
for i = 1, #resources do
  local e = resources[i]
  local c = rletters[e.name] or sym_for("resource:" .. e.name, "abdefghjlmnpqwxyz")
  legend["resource:" .. e.name] = c
  local gx = math.floor((math.floor(e.position.x) - x0) / step) + 1
  local gy = math.floor((math.floor(e.position.y) - y0) / step) + 1
  if grid[gy] and grid[gy][gx] and grid[gy][gx] ~= "?" then grid[gy][gx] = c end
end

for i = 1, #obstacles do
  local e = obstacles[i]
  local gx = math.floor((math.floor(e.position.x) - x0) / step) + 1
  local gy = math.floor((math.floor(e.position.y) - y0) / step) + 1
  local c = e.type == "tree" and "t" or (e.type == "cliff" and "|" or "r")
  if grid[gy] and grid[gy][gx] and grid[gy][gx] == "." then grid[gy][gx] = c end
  legend[e.type == "tree" and "tree" or (e.type == "cliff" and "cliff" or "rock")] = c
end

local arrows = { [defines.direction.north] = "^", [defines.direction.east] = ">", [defines.direction.south] = "v", [defines.direction.west] = "<" }
local dir_types = { ["transport-belt"] = true, ["underground-belt"] = true, splitter = true, loader = true, ["loader-1x1"] = true, inserter = true }
local ug_belts = {}
for i = 1, #buildings do
  local e = buildings[i]
  local et = e.type
  local name = (et == "entity-ghost") and ("ghost:" .. e.ghost_name) or e.name
  if et == "underground-belt" and #ug_belts < 64 then
    pcall(function()
      local nb = e.underground_belt_neighbour
      ug_belts[#ug_belts + 1] = {
        name = e.name,
        unit_number = e.unit_number,
        position = MCP.P(e.position),
        direction = MCP.dir(e.direction),
        type = e.belt_to_ground_type,
        paired = (nb ~= nil and nb.valid == true),
        neighbour = (nb and nb.valid) and MCP.P(nb.position) or nil,
      }
    end)
  end
  local c
  if dir_types[et] and arrows[e.direction] then
    c = arrows[e.direction]
    legend["(belt/splitter/inserter facing)"] = "^>v<"
  elseif et == "character" then
    c = "@"
    legend["character"] = "@"
  else
    c = sym_for(name)
  end
  local bb = e.bounding_box
  local ex0, ey0 = math.floor(bb.left_top.x + 0.01), math.floor(bb.left_top.y + 0.01)
  local ex1, ey1 = math.ceil(bb.right_bottom.x - 0.01) - 1, math.ceil(bb.right_bottom.y - 0.01) - 1
  if ex1 < ex0 then ex1 = ex0 end
  if ey1 < ey0 then ey1 = ey0 end
  local gx0 = math.floor((ex0 - x0) / step) + 1
  local gx1 = math.floor((ex1 - x0) / step) + 1
  local gy0 = math.floor((ey0 - y0) / step) + 1
  local gy1 = math.floor((ey1 - y0) / step) + 1
  for gy = gy0, gy1 do
    for gx = gx0, gx1 do
      if grid[gy] and grid[gy][gx] and grid[gy][gx] ~= "?" then grid[gy][gx] = c end
    end
  end
end

local lines = {}
for gy = 1, gh do lines[gy] = table.concat(grid[gy]) end
local leg = {}
for name, c in pairs(legend) do leg[#leg + 1] = c .. " = " .. name end
table.sort(leg)
leg[#leg + 1] = ". = empty ground"
local note = (step > 1)
  and string.format("row 1 = y %d, column 1 = x %d; each char is %dx%d tiles (step=%d)", y0, x0, step, step, step)
  or ("row 1 = y " .. y0 .. ", column 1 = x " .. x0 .. "; each char is one tile")
return {
  surface = surface.name,
  origin = { x = x0, y = y0 },
  width = gw,
  height = gh,
  step = (step > 1) and step or nil,
  area_tiles = (step > 1) and { width = w, height = h } or nil,
  note = note,
  map = table.concat(lines, "\n"),
  legend = leg,
  underground_belts = (#ug_belts > 0) and MCP.arr(ug_belts) or nil,
}
