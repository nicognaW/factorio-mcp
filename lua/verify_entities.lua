-- verify_entities: high-speed chunk-grouped batch verification of expected entities
-- Strictly zero-cheat: only inspects own force in charted chunks; never leaks fog-of-war.
local surface = MCP.surface(args)
local force = MCP.force(args)
local expected = args.expected
if type(expected) ~= "table" or #expected == 0 then
  MCP.err("expected must be a non-empty array of {name, x/y or position, direction?, recipe?, belt_to_ground_type?}")
end
if #expected > 2000 then
  MCP.err("maximum 2000 expected entities per verify_entities call")
end

local default_tol = tonumber(args.tolerance) or 0.5
if default_tol < 0.05 then default_tol = 0.05 end
if default_tol > 2.0 then default_tol = 2.0 end
local include_present = args.include_present == true
local max_mismatches = tonumber(args.max_mismatches) or 200
if max_mismatches < 1 then max_mismatches = 1 end
if max_mismatches > 2000 then max_mismatches = 2000 end

local function parse_dir(v)
  if v == nil then return nil end
  if type(v) == "number" then return v end
  if type(v) == "string" then
    local k = string.lower(v)
    if defines.direction[k] ~= nil then return defines.direction[k] end
    local n = tonumber(k)
    if n ~= nil then return n end
  end
  return nil
end

-- Pass 1: parse expected list, enforce fog-of-war, collect unique charted 32x32 chunks
local items = {}
local chunks = {}
local chunk_list = {}
local uncharted = {}
local uncharted_count = 0

for i = 1, #expected do
  local raw = expected[i]
  if type(raw) ~= "table" then
    MCP.err("expected[" .. tostring(i) .. "] must be an object")
  end
  local name = raw.name
  if type(name) ~= "string" or name == "" then
    MCP.err("expected[" .. tostring(i) .. "] missing entity name")
  end
  local px, py
  if type(raw.position) == "table" then
    px = tonumber(raw.position.x or raw.position[1])
    py = tonumber(raw.position.y or raw.position[2])
  else
    px = tonumber(raw.x)
    py = tonumber(raw.y)
  end
  if px == nil or py == nil then
    MCP.err("expected[" .. tostring(i) .. "] missing x/y or position")
  end
  local tol = tonumber(raw.tolerance) or default_tol
  if tol < 0.05 then tol = 0.05 end
  if tol > 2.0 then tol = 2.0 end

  local btg = raw.belt_to_ground_type
  if btg == nil and (raw.type == "input" or raw.type == "output") then
    btg = raw.type
  end

  local exp_dir = parse_dir(raw.direction)
  local charted = MCP.is_charted(surface, force, px, py)
  if not charted then
    uncharted_count = uncharted_count + 1
    if #uncharted < max_mismatches then
      uncharted[#uncharted + 1] = {
        index = i - 1,
        name = name,
        position = { x = MCP.round(px, 2), y = MCP.round(py, 2) },
      }
    end
  else
    local cx, cy = math.floor(px / 32), math.floor(py / 32)
    local ckey = cx .. "," .. cy
    if not chunks[ckey] then
      chunks[ckey] = true
      chunk_list[#chunk_list + 1] = { cx = cx, cy = cy }
    end
    items[#items + 1] = {
      idx = i - 1,
      name = name,
      x = px,
      y = py,
      tol = tol,
      dir = exp_dir,
      recipe = (type(raw.recipe) == "string" and raw.recipe ~= "") and raw.recipe or nil,
      btg = (btg == "input" or btg == "output") and btg or nil,
    }
  end
end

-- Pass 2: fetch own-force entities once per unique charted chunk and build integer-tile spatial hash
local grid = {}
local seen_uid = {}
local seen_anon = {}
local floor = math.floor
local abs = math.abs

for ci = 1, #chunk_list do
  local c = chunk_list[ci]
  local x0, y0 = c.cx * 32 - 2, c.cy * 32 - 2
  local x1, y1 = (c.cx + 1) * 32 + 2, (c.cy + 1) * 32 + 2
  local ents = surface.find_entities_filtered({
    area = { { x0, y0 }, { x1, y1 } },
    force = force,
  })
  for ei = 1, #ents do
    local e = ents[ei]
    if e.valid and e.type ~= "character" and e.type ~= "tile-ghost" then
      local uid = e.unit_number
      local dup = false
      if uid then
        if seen_uid[uid] then dup = true else seen_uid[uid] = true end
      else
        local ep = e.position
        local ak = e.name .. "@" .. tostring(MCP.round(ep.x, 2)) .. "," .. tostring(MCP.round(ep.y, 2))
        if seen_anon[ak] then dup = true else seen_anon[ak] = true end
      end
      if not dup then
        local ep = e.position
        local gkey = floor(ep.x) .. "," .. floor(ep.y)
        local bucket = grid[gkey]
        if not bucket then
          bucket = {}
          grid[gkey] = bucket
        end
        bucket[#bucket + 1] = e
      end
    end
  end
end

-- Pass 3: match every expected entity in O(1) tile-neighborhood lookups
local present_count = 0
local missing_count = 0
local misdirected_count = 0
local wrong_recipe_count = 0
local wrong_belt_type_count = 0
local ghost_count = 0
local unpaired_ug_count = 0

local present = {}
local missing = {}
local misdirected = {}
local wrong_recipe = {}
local wrong_belt_type = {}
local unpaired_ug = {}

local function entity_recipe_name(e)
  local ok, rec = pcall(function() return e.get_recipe() end)
  if ok and rec then return rec.name end
  return nil
end

local function entity_btg(e)
  if e.type ~= "underground-belt" then return nil end
  local ok, v = pcall(function() return e.belt_to_ground_type end)
  if ok then return v end
  return nil
end

for i = 1, #items do
  local it = items[i]
  local tx0, ty0 = floor(it.x), floor(it.y)
  local tr = math.ceil(it.tol)

  local best_exact = nil
  local best_exact_d2 = 1e9
  local best_same = nil
  local best_same_d2 = 1e9
  local has_ghost = false
  local others = {}

  for dx = -tr, tr do
    for dy = -tr, tr do
      local bucket = grid[(tx0 + dx) .. "," .. (ty0 + dy)]
      if bucket then
        for bi = 1, #bucket do
          local e = bucket[bi]
          local ep = e.position
          local ex, ey = ep.x, ep.y
          if abs(ex - it.x) <= it.tol and abs(ey - it.y) <= it.tol then
            local d2 = (ex - it.x) * (ex - it.x) + (ey - it.y) * (ey - it.y)
            if e.type == "entity-ghost" then
              if e.ghost_name == it.name then has_ghost = true end
            elseif e.name == it.name then
              local dir_ok = (it.dir == nil) or (not e.supports_direction) or (e.direction == it.dir)
              local rec_ok = (it.recipe == nil) or (entity_recipe_name(e) == it.recipe)
              local btg_ok = (it.btg == nil) or (entity_btg(e) == it.btg)
              if dir_ok and rec_ok and btg_ok then
                if d2 < best_exact_d2 then
                  best_exact = e
                  best_exact_d2 = d2
                end
              else
                if d2 < best_same_d2 then
                  best_same = e
                  best_same_d2 = d2
                end
              end
            else
              if #others < 3 then
                local o = { name = e.name, position = MCP.P(ep) }
                if e.unit_number then o.unit_number = e.unit_number end
                if e.supports_direction then o.direction = MCP.dir(e.direction) end
                others[#others + 1] = o
              end
            end
          end
        end
      end
    end
  end

  if best_exact then
    present_count = present_count + 1
    if best_exact.type == "underground-belt" then
      local nb = nil
      pcall(function() nb = best_exact.underground_belt_neighbour end)
      if not nb or not nb.valid then
        unpaired_ug_count = unpaired_ug_count + 1
        if #unpaired_ug < max_mismatches then
          local btg = entity_btg(best_exact) or "input"
          unpaired_ug[#unpaired_ug + 1] = {
            index = it.idx,
            name = best_exact.name,
            unit_number = best_exact.unit_number,
            position = MCP.P(best_exact.position),
            direction = MCP.dir(best_exact.direction),
            belt_to_ground_type = btg,
            expected_pair_type = (btg == "input") and "output" or "input",
          }
        end
      end
    end
    if include_present then
      local p = {
        index = it.idx,
        name = best_exact.name,
        position = MCP.P(best_exact.position),
      }
      if best_exact.unit_number then p.unit_number = best_exact.unit_number end
      if best_exact.supports_direction then p.direction = MCP.dir(best_exact.direction) end
      present[#present + 1] = p
    end
  elseif best_same then
    local e = best_same
    local pos = MCP.P(e.position)
    if it.dir ~= nil and e.supports_direction and e.direction ~= it.dir then
      misdirected_count = misdirected_count + 1
      if #misdirected < max_mismatches then
        misdirected[#misdirected + 1] = {
          index = it.idx,
          name = e.name,
          unit_number = e.unit_number,
          position = pos,
          expected_direction = MCP.dir(it.dir),
          actual_direction = MCP.dir(e.direction),
        }
      end
    end
    if it.recipe ~= nil then
      local actual_rec = entity_recipe_name(e)
      if actual_rec ~= it.recipe then
        wrong_recipe_count = wrong_recipe_count + 1
        if #wrong_recipe < max_mismatches then
          wrong_recipe[#wrong_recipe + 1] = {
            index = it.idx,
            name = e.name,
            unit_number = e.unit_number,
            position = pos,
            expected_recipe = it.recipe,
            actual_recipe = actual_rec,
          }
        end
      end
    end
    if it.btg ~= nil then
      local actual_btg = entity_btg(e)
      if actual_btg ~= it.btg then
        wrong_belt_type_count = wrong_belt_type_count + 1
        if #wrong_belt_type < max_mismatches then
          wrong_belt_type[#wrong_belt_type + 1] = {
            index = it.idx,
            name = e.name,
            unit_number = e.unit_number,
            position = pos,
            expected_type = it.btg,
            actual_type = actual_btg,
          }
        end
      end
    end
  else
    missing_count = missing_count + 1
    if has_ghost then ghost_count = ghost_count + 1 end
    if #missing < max_mismatches then
      local m = {
        index = it.idx,
        name = it.name,
        position = { x = MCP.round(it.x, 2), y = MCP.round(it.y, 2) },
      }
      if it.dir ~= nil then m.expected_direction = MCP.dir(it.dir) end
      if it.recipe ~= nil then m.expected_recipe = it.recipe end
      if it.btg ~= nil then m.expected_type = it.btg end
      if has_ghost then m.ghost_present = true end
      if #others > 0 then m.actual_at_position = MCP.arr(others) end
      missing[#missing + 1] = m
    end
  end
end

local all_ok = (
  missing_count == 0
  and misdirected_count == 0
  and wrong_recipe_count == 0
  and wrong_belt_type_count == 0
  and uncharted_count == 0
)

local res = {
  surface = surface.name,
  force = force.name,
  total = #expected,
  chunks_scanned = #chunk_list,
  all_ok = all_ok,
  present_count = present_count,
  missing_count = missing_count,
  misdirected_count = misdirected_count,
  wrong_recipe_count = wrong_recipe_count,
  wrong_belt_type_count = wrong_belt_type_count,
  uncharted_count = uncharted_count,
  ghosts_matching_count = (ghost_count > 0) and ghost_count or nil,
  missing = MCP.arr(missing),
  misdirected = MCP.arr(misdirected),
  wrong_recipe = MCP.arr(wrong_recipe),
  wrong_belt_type = (#wrong_belt_type > 0) and MCP.arr(wrong_belt_type) or nil,
  unpaired_underground_count = (unpaired_ug_count > 0) and unpaired_ug_count or nil,
  unpaired_underground_belts = (unpaired_ug_count > 0) and MCP.arr(unpaired_ug) or nil,
  underground_warning = (unpaired_ug_count > 0) and string.format(
    "%d verified underground-belt(s) have no paired neighbour (check missing exit/entry or max underground distance).",
    unpaired_ug_count
  ) or nil,
  uncharted = (uncharted_count > 0) and MCP.arr(uncharted) or nil,
}
if include_present then
  res.present = MCP.arr(present)
end
return res
