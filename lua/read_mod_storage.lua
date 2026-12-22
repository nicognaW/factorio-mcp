-- Read any mod's persistent `storage` table (runs inside that mod's Lua state).
local cur = storage
for _, k in ipairs(args.path or {}) do
  if type(cur) ~= "table" then MCP.err("cannot descend into a " .. type(cur)) end
  local nxt = cur[k]
  if nxt == nil and type(k) == "string" and tonumber(k) then nxt = cur[tonumber(k)] end
  cur = nxt
  if cur == nil then MCP.err("no key " .. tostring(k)) end
end
if args.keys_only and type(cur) == "table" then
  local keys, n = {}, 0
  local cap = args.max_entries or 200
  for k, v in pairs(cur) do
    n = n + 1
    if n <= cap then
      local d = type(v)
      if d == "table" then d = "table(" .. table_size(v) .. ")" end
      keys[tostring(k)] = d
    end
  end
  return { count = n, truncated = n > cap or nil, keys = keys }
end
return { value = MCP.S(cur, args.depth or 3, nil, args.max_entries or 200) }
