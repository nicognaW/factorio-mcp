-- bp_records: shared helpers to walk the blueprint library (game shelf or a player's shelf)
local function shelf_records(args)
  if (args.shelf or "game") == "game" then return game.blueprints, "game" end
  local pl = MCP.player(args)
  return pl.blueprints, "player:" .. pl.name
end
local function rec_info(rec, depth, max_depth)
  local e = { type = rec.type }
  pcall(function() e.record_id = rec.record_id end)
  pcall(function() e.label = rec.label end)
  pcall(function() local d = rec.blueprint_description if d and d ~= "" then e.description = d:sub(1, 300) end end)
  pcall(function() e.is_preview = rec.is_preview or nil end)
  pcall(function() if rec.type == "blueprint" then e.entity_count = rec.get_blueprint_entity_count() end end)
  pcall(function()
    local icons = rec.preview_icons or rec.default_icons
    if icons then local l = {} for _, i in pairs(icons) do l[#l + 1] = (i.signal and i.signal.name) or i.name end e.icons = l end
  end)
  if rec.type == "blueprint-book" then
    local ok = pcall(function()
      e.contents_size = rec.contents_size
      if depth < max_depth then
        local c = {}
        for idx, child in pairs(rec.contents) do
          local ci = rec_info(child, depth + 1, max_depth)
          ci.index = idx
          c[#c + 1] = ci
        end
        table.sort(c, function(a, b) return a.index < b.index end)
        e.contents = c
      end
    end)
  end
  return e
end
-- path = {top_index, book_index, ...}
local function resolve(args)
  local recs, shelf = shelf_records(args)
  local path = args.path
  if not path or #path == 0 then MCP.err("path (list of indices) is required") end
  local cur = recs[path[1]]
  if not cur then MCP.err("no record at top-level index " .. tostring(path[1]) .. " in shelf " .. shelf) end
  for i = 2, #path do
    if cur.type ~= "blueprint-book" then MCP.err("path element " .. (i - 1) .. " is not a book") end
    local nxt = cur.contents[path[i]]
    if not nxt then MCP.err("no record at index " .. tostring(path[i]) .. " of book " .. tostring(cur.label)) end
    cur = nxt
  end
  return cur, shelf
end
