-- Read live circuit network signals (red & green wires) on one entity or across an area.
local s = MCP.surface(args)

local function sig_key(sig)
  local t = sig.type or "item"
  local base = (t == "item") and sig.name or (t .. ":" .. sig.name)
  if sig.quality and sig.quality ~= "normal" then
    return base .. "@" .. sig.quality
  end
  return base
end

local function read_entity_signals(e)
  local red, green = {}, {}
  local has_any = false
  local ok_r, r_net = pcall(function() return e.get_circuit_network(defines.wire_connector_id.circuit_red) end)
  if ok_r and r_net and r_net.signals then
    for _, sv in pairs(r_net.signals) do
      red[sig_key(sv.signal)] = sv.count
      has_any = true
    end
  end
  local ok_g, g_net = pcall(function() return e.get_circuit_network(defines.wire_connector_id.circuit_green) end)
  if ok_g and g_net and g_net.signals then
    for _, sv in pairs(g_net.signals) do
      green[sig_key(sv.signal)] = sv.count
      has_any = true
    end
  end
  -- Also check combinator outputs if present
  local ok_ro, ro_net = pcall(function() return e.get_circuit_network(defines.wire_connector_id.combinator_output_red) end)
  if ok_ro and ro_net and ro_net.signals then
    for _, sv in pairs(ro_net.signals) do
      red[sig_key(sv.signal)] = sv.count
      has_any = true
    end
  end
  local ok_go, go_net = pcall(function() return e.get_circuit_network(defines.wire_connector_id.combinator_output_green) end)
  if ok_go and go_net and go_net.signals then
    for _, sv in pairs(go_net.signals) do
      green[sig_key(sv.signal)] = sv.count
      has_any = true
    end
  end
  if not has_any then return nil end
  return {
    name = e.name,
    unit_number = e.unit_number,
    position = MCP.P(e.position),
    red = next(red) and red or nil,
    green = next(green) and green or nil,
  }
end

if args.unit_number ~= nil then
  local target = nil
  for _, e in pairs(s.find_entities_filtered({ force = MCP.force(args) })) do
    if e.unit_number == args.unit_number then target = e; break end
  end
  if not target then MCP.err("entity unit_number " .. tostring(args.unit_number) .. " not found on " .. s.name) end
  local res = read_entity_signals(target)
  return res or { name = target.name, unit_number = target.unit_number, position = MCP.P(target.position), red = {}, green = {} }
end

local area = MCP.area(args, 16)
local flt = { area = area, force = MCP.force(args) }
if args.name then flt.name = args.name end
local ents = s.find_entities_filtered(flt)
local limit = args.limit or 40
local out = {}
for _, e in pairs(ents) do
  local info = read_entity_signals(e)
  if info then
    out[#out + 1] = info
    if #out >= limit then break end
  end
end
return { surface = s.name, count = #out, entities = MCP.arr(out) }
