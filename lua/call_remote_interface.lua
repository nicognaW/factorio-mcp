-- Call remote.call(interface, function, ...) with positional arguments.
local fns = remote.interfaces[args.interface]
if not fns then MCP.err("no remote interface " .. tostring(args.interface)) end
if not fns[args["function"]] then MCP.err("interface " .. tostring(args.interface) .. " has no function " .. tostring(args["function"])) end
local a = args.arguments or {}
local vals = table.pack(remote.call(args.interface, args["function"], table.unpack(a, 1, args.n or #a)))
if vals.n <= 1 then return { result = vals[1] } end
local out = {}
for i = 1, vals.n do out[i] = vals[i] end
return { result = vals[1], results = out }
