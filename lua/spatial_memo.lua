-- Persistent zero-cheat spatial engineering memo system stored in Factorio save `storage.__factorio_mcp_memos`.
-- Lets multi-agent sessions leave zone notes (e.g. intentional sushi mall, reserved bus, do-not-merge)
-- that survive context compactions and automatically attach when agents place/rotate/mine inside the zone.

local surface = MCP.surface(args)
local action = tostring(args.action or "query")
local sname = surface.name

storage.__factorio_mcp_memos = storage.__factorio_mcp_memos or {}
local store = storage.__factorio_mcp_memos
store[sname] = store[sname] or {}
local by_id = store[sname]

local function normalize_area(a)
  if type(a) == "table" then
    if a.left_top and a.right_bottom then
      local x1 = tonumber(a.left_top.x or a.left_top[1])
      local y1 = tonumber(a.left_top.y or a.left_top[2])
      local x2 = tonumber(a.right_bottom.x or a.right_bottom[1])
      local y2 = tonumber(a.right_bottom.y or a.right_bottom[2])
      if x1 and y1 and x2 and y2 then
        return {
          left_top = { x = math.min(x1, x2), y = math.min(y1, y2) },
          right_bottom = { x = math.max(x1, x2), y = math.max(y1, y2) },
        }
      end
    elseif a[1] and a[2] then
      local x1 = tonumber(a[1].x or a[1][1])
      local y1 = tonumber(a[1].y or a[1][2])
      local x2 = tonumber(a[2].x or a[2][1])
      local y2 = tonumber(a[2].y or a[2][2])
      if x1 and y1 and x2 and y2 then
        return {
          left_top = { x = math.min(x1, x2), y = math.min(y1, y2) },
          right_bottom = { x = math.max(x1, x2), y = math.max(y1, y2) },
        }
      end
    end
  end
  return nil
end

if action == "write" then
  local note = tostring(args.note or args.text or "")
  if note == "" then
    MCP.err("memo_write requires a non-empty `note`")
  end
  if #note > 400 then
    note = note:sub(1, 400)
  end
  local area = normalize_area(args.area)
  if not area then
    local px = tonumber(args.x or (type(args.position) == "table" and (args.position.x or args.position[1])))
    local py = tonumber(args.y or (type(args.position) == "table" and (args.position.y or args.position[2])))
    if not (px and py) then
      MCP.err("memo_write requires `area` or `x`/`y` (or `position`)")
    end
    local r = math.max(0.5, math.min(64, tonumber(args.radius) or 4))
    area = {
      left_top = { x = MCP.round(px - r, 2), y = MCP.round(py - r, 2) },
      right_bottom = { x = MCP.round(px + r, 2), y = MCP.round(py + r, 2) },
    }
  end
  local id = args.id and tostring(args.id) or ""
  if id == "" then
    storage.__factorio_mcp_memo_seq = (storage.__factorio_mcp_memo_seq or 0) + 1
    id = string.format("memo-%d", storage.__factorio_mcp_memo_seq)
  end
  local tag = (type(args.tag) == "string" and args.tag ~= "") and args.tag or "note"
  local warn_on_touch = (args.warn_on_touch ~= false)
  local rec = {
    id = id,
    surface = sname,
    tag = tag,
    note = note,
    area = area,
    warn_on_touch = warn_on_touch,
    updated_tick = game.tick,
  }
  by_id[id] = rec
  -- Keep bounded (max 128 memos per surface)
  local count = 0
  for _ in pairs(by_id) do count = count + 1 end
  if count > 128 then
    local oldest_k, oldest_t = nil, math.huge
    for k, m in pairs(by_id) do
      if k ~= id and (m.updated_tick or 0) < oldest_t then
        oldest_k = k
        oldest_t = m.updated_tick or 0
      end
    end
    if oldest_k then by_id[oldest_k] = nil end
  end
  return {
    ok = true,
    action = "write",
    memo = rec,
  }
end

if action == "delete" then
  local id = tostring(args.id or "")
  if id == "" then
    MCP.err("memo_delete requires `id`")
  end
  local existed = by_id[id] ~= nil
  by_id[id] = nil
  return {
    ok = true,
    action = "delete",
    id = id,
    deleted = existed,
  }
end

-- Default action: query
local q_area = normalize_area(args.area)
if not q_area then
  local px = tonumber(args.x or (type(args.position) == "table" and (args.position.x or args.position[1])))
  local py = tonumber(args.y or (type(args.position) == "table" and (args.position.y or args.position[2])))
  if px and py then
    local r = math.max(0.5, math.min(256, tonumber(args.radius) or 16))
    q_area = {
      left_top = { x = px - r, y = py - r },
      right_bottom = { x = px + r, y = py + r },
    }
  end
end
local want_tag = (type(args.tag) == "string" and args.tag ~= "") and args.tag or nil
local q_sub = (type(args.query) == "string" and args.query ~= "") and string.lower(args.query) or nil
local limit = math.max(1, math.min(128, math.floor(tonumber(args.limit) or 64)))

local out = {}
for _, m in pairs(by_id) do
  local pass = true
  if want_tag and m.tag ~= want_tag then pass = false end
  if pass and q_sub then
    local hay = string.lower(tostring(m.id or "") .. " " .. tostring(m.tag or "") .. " " .. tostring(m.note or ""))
    if not string.find(hay, q_sub, 1, true) then pass = false end
  end
  if pass and q_area and m.area then
    local a = m.area
    if a.right_bottom.x < q_area.left_top.x or a.left_top.x > q_area.right_bottom.x
      or a.right_bottom.y < q_area.left_top.y or a.left_top.y > q_area.right_bottom.y
    then
      pass = false
    end
  end
  if pass then
    out[#out + 1] = m
  end
end
table.sort(out, function(a, b) return (a.updated_tick or 0) > (b.updated_tick or 0) end)
if #out > limit then
  local trimmed = {}
  for i = 1, limit do trimmed[i] = out[i] end
  out = trimmed
end

return {
  ok = true,
  surface = sname,
  count = #out,
  memos = MCP.arr(out),
}
