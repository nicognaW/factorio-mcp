-- Active mods, remote interfaces, and optional startup/global settings.
local r = { mods = script.active_mods, interfaces = {} }
for name, fns in pairs(remote.interfaces) do
  local l = {}
  for fn, _ in pairs(fns) do l[#l + 1] = fn end
  table.sort(l)
  r.interfaces[name] = MCP.arr(l)
end
if args.include_settings then
  local lim = args.settings_limit or 200
  local function grab(src)
    local out, n = {}, 0
    for k, v in pairs(src) do
      if not args.mod or k:find(args.mod, 1, true) then
        n = n + 1
        if n <= lim then out[k] = MCP.S(v.value) end
      end
    end
    if n > lim then out["__truncated__"] = (n - lim) .. " more settings omitted" end
    return out
  end
  r.settings = { startup = grab(settings.startup), global = grab(settings.global) }
end
return r
