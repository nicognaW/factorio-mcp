-- ai_personal_logistics: 100% Fair-Play Factorio 2.1 Character Personal Logistic Requests & Auto-Trash.
-- Uses native `character.get_requester_point()` / `LuaLogisticSection` / `defines.inventory.character_trash`.
-- Zero cheats: real logistic robots fly all deliveries & trash pickups; mutations require `logistic-robotics` researched.

local agent_id = args.agent_id or "ai"
local action = tostring(args.action or "get")
local agents = storage and storage.__factorio_mcp_agents
local rec = agents and agents[agent_id]
if not rec or not rec.entity or not rec.entity.valid then
  return { ok = false, reason = "agent_not_spawned", hint = "Call ai_spawn() first before configuring personal logistics." }
end
local c = rec.entity
local force = c.force

local tech = force.technologies and force.technologies["logistic-robotics"]
local unlocked = (tech ~= nil and tech.researched == true)

local main_inv = c.get_inventory(defines.inventory.character_main)
local trash_inv = c.get_inventory(defines.inventory.character_trash)

local function inv_slots_summary(inv)
  if not inv or not inv.valid then
    return { used = 0, total = 0, free = 0 }, {}
  end
  local total = #inv
  local used = total - inv.count_empty_stacks()
  return { used = used, total = total, free = math.max(0, total - used) }, MCP.contents(inv)
end

if not unlocked then
  if action == "get" then
    local t_slots, t_contents = inv_slots_summary(trash_inv)
    local m_slots = inv_slots_summary(main_inv)
    return {
      ok = true,
      agent_id = agent_id,
      unlocked = false,
      enabled = false,
      trash_not_requested = false,
      sections = MCP.arr({}),
      trash_inventory = t_contents,
      trash_slots = t_slots,
      main_slots = m_slots,
      hint = "Research 'logistic-robotics' to enable personal logistic requests and auto-trash.",
    }
  end
  return {
    ok = false,
    unlocked = false,
    reason = "logistic_robotics_not_researched",
    hint = "Fair-play gate: research 'logistic-robotics' first via ai_research(technology='logistic-robotics') before using personal logistic requests or auto-trash.",
  }
end

local rp = nil
pcall(function() rp = c.get_requester_point() end)
if not rp or not rp.valid then
  return {
    ok = false,
    unlocked = unlocked,
    reason = "no_requester_point",
    hint = "Character entity has no requester point available.",
  }
end

local function read_sections()
  local secs = {}
  local sc = rp.sections_count or 0
  for i = 1, sc do
    local sec = rp.get_section(i)
    if sec and sec.valid then
      local fl = {}
      local fc = sec.filters_count or 0
      for slot = 1, fc do
        local f = nil
        pcall(function() f = sec.get_slot(slot) end)
        if f and f.value and f.value.name then
          local row = {
            slot = slot,
            name = f.value.name,
            quality = f.value.quality or "normal",
            comparator = f.value.comparator or "=",
            min = f.min or 0,
          }
          if f.max ~= nil and f.max < 4294967295 then
            row.max = f.max
          end
          fl[#fl + 1] = row
        end
      end
      secs[#secs + 1] = {
        index = i,
        group = sec.group or "",
        active = sec.active == true,
        filters = MCP.arr(fl),
      }
    end
  end
  return secs
end

local function build_state()
  local trash_contents = {}
  local trash_used, trash_total = 0, 0
  if trash_inv and trash_inv.valid then
    trash_contents = MCP.contents(trash_inv)
    trash_total = #trash_inv
    trash_used = trash_total - trash_inv.count_empty_stacks()
  end
  local main_used, main_total = 0, 0
  if main_inv and main_inv.valid then
    main_total = #main_inv
    main_used = main_total - main_inv.count_empty_stacks()
  end
  return {
    ok = true,
    agent_id = agent_id,
    unlocked = unlocked,
    enabled = rp.enabled == true,
    trash_not_requested = rp.trash_not_requested == true,
    sections = MCP.arr(read_sections()),
    trash_inventory = trash_contents,
    trash_slots = { used = trash_used, total = trash_total, free = math.max(0, trash_total - trash_used) },
    main_slots = { used = main_used, total = main_total, free = math.max(0, main_total - main_used) },
  }
end

if action == "get" then
  local out = build_state()
  if not unlocked then
    out.hint = "Research 'logistic-robotics' to enable personal logistic requests and auto-trash."
  end
  return out
end

if not unlocked then
  return {
    ok = false,
    unlocked = false,
    reason = "logistic_robotics_not_researched",
    hint = "Fair-play gate: research 'logistic-robotics' first via ai_research(technology='logistic-robotics') before using personal logistic requests or auto-trash.",
  }
end

local function ensure_section(idx, group_name)
  local target_idx = tonumber(idx) or 1
  if target_idx < 1 then target_idx = 1 end
  while (rp.sections_count or 0) < target_idx do
    local added = rp.add_section(group_name or "")
    if not added then break end
  end
  local sec = rp.get_section(target_idx)
  if not sec or not sec.valid then
    MCP.err("failed to access logistic section " .. tostring(target_idx))
  end
  if group_name ~= nil and group_name ~= "" then
    pcall(function() sec.group = tostring(group_name) end)
  end
  return sec, target_idx
end

if action == "set" then
  if args.enabled ~= nil then
    rp.enabled = (args.enabled == true)
  else
    rp.enabled = true
  end
  if args.trash_not_requested ~= nil then
    rp.trash_not_requested = (args.trash_not_requested == true)
  end
  local sec, sec_idx = ensure_section(args.section_index, args.section_group)
  if args.active ~= nil then
    pcall(function() sec.active = (args.active == true) end)
  end

  local reqs = args.requests
  local upserted = {}
  local errors = {}
  if type(reqs) == "table" then
    -- Support both array [{name, min, max?, quality?, comparator?}] and map {item: min | {min, max}}
    local list = {}
    if #reqs > 0 then
      list = reqs
    else
      for k, v in pairs(reqs) do
        if type(k) == "string" then
          if type(v) == "number" then
            list[#list + 1] = { name = k, min = v }
          elseif type(v) == "table" then
            local row = { name = k, min = v.min or 0, max = v.max, quality = v.quality, comparator = v.comparator }
            list[#list + 1] = row
          end
        end
      end
      table.sort(list, function(a, b) return tostring(a.name) < tostring(b.name) end)
    end

    for _, req in ipairs(list) do
      local item_name = type(req) == "table" and req.name or nil
      if type(item_name) ~= "string" or item_name == "" then
        errors[#errors + 1] = { error = "missing_item_name" }
      elseif not (prototypes and prototypes.item and prototypes.item[item_name]) then
        errors[#errors + 1] = { name = item_name, error = "unknown_item_prototype" }
      else
        local quality = tostring(req.quality or "normal")
        local comp = tostring(req.comparator or "=")
        local mn = math.max(0, math.floor(tonumber(req.min) or 0))
        local mx = nil
        if req.max ~= nil then
          mx = math.max(mn, math.floor(tonumber(req.max) or mn))
        end
        -- Find existing slot for (item_name, quality, comp) or first empty slot
        local fc = sec.filters_count or 0
        local match_slot = nil
        local empty_slot = nil
        for slot = 1, fc do
          local f = nil
          pcall(function() f = sec.get_slot(slot) end)
          if f and f.value and f.value.name then
            if f.value.name == item_name
              and (f.value.quality or "normal") == quality
              and (f.value.comparator or "=") == comp
            then
              match_slot = slot
              break
            end
          elseif not empty_slot then
            empty_slot = slot
          end
        end
        local slot_idx = match_slot or empty_slot or (fc + 1)
        local payload = {
          value = { name = item_name, quality = quality, comparator = comp },
          min = mn,
        }
        if mx ~= nil then
          payload.max = mx
        end
        local ok_set, err_set = pcall(function() sec.set_slot(slot_idx, payload) end)
        if ok_set then
          upserted[#upserted + 1] = {
            slot = slot_idx,
            name = item_name,
            quality = quality,
            min = mn,
            max = mx,
            auto_trash = (mn == 0 and mx == 0) or nil,
          }
        else
          errors[#errors + 1] = { name = item_name, error = tostring(err_set) }
        end
      end
    end
  end

  local out = build_state()
  out.action = "set"
  out.section_index = sec_idx
  out.upserted_count = #upserted
  out.upserted = MCP.arr(upserted)
  if #errors > 0 then
    out.errors = MCP.arr(errors)
    if #upserted == 0 then out.ok = false end
  end
  return out
elseif action == "remove" then
  local targets = {}
  if type(args.names) == "table" then
    for _, nm in ipairs(args.names) do
      if type(nm) == "string" and nm ~= "" then targets[nm] = true end
    end
  end
  if type(args.requests) == "table" then
    for _, req in ipairs(args.requests) do
      if type(req) == "table" and type(req.name) == "string" and req.name ~= "" then
        targets[req.name] = true
      elseif type(req) == "string" and req ~= "" then
        targets[req] = true
      end
    end
  end
  if type(args.name) == "string" and args.name ~= "" then
    targets[args.name] = true
  end
  if not next(targets) then
    return { ok = false, reason = "missing_names", hint = "Pass `names: ['iron-plate', ...]` to remove personal logistic requests." }
  end
  local removed = {}
  local sc = rp.sections_count or 0
  local start_i = tonumber(args.section_index) or 1
  local end_i = tonumber(args.section_index) or sc
  for i = math.max(1, start_i), math.min(sc, end_i) do
    local sec = rp.get_section(i)
    if sec and sec.valid then
      local fc = sec.filters_count or 0
      for slot = 1, fc do
        local f = nil
        pcall(function() f = sec.get_slot(slot) end)
        if f and f.value and f.value.name and targets[f.value.name] then
          pcall(function() sec.clear_slot(slot) end)
          removed[#removed + 1] = { section = i, slot = slot, name = f.value.name }
        end
      end
    end
  end
  local out = build_state()
  out.action = "remove"
  out.removed_count = #removed
  out.removed = MCP.arr(removed)
  return out
elseif action == "clear" then
  local cleared = 0
  local sc = rp.sections_count or 0
  local start_i = tonumber(args.section_index) or 1
  local end_i = tonumber(args.section_index) or sc
  for i = math.max(1, start_i), math.min(sc, end_i) do
    local sec = rp.get_section(i)
    if sec and sec.valid then
      local fc = sec.filters_count or 0
      for slot = 1, fc do
        local f = nil
        pcall(function() f = sec.get_slot(slot) end)
        if f and f.value and f.value.name then
          pcall(function() sec.clear_slot(slot) end)
          cleared = cleared + 1
        end
      end
    end
  end
  local out = build_state()
  out.action = "clear"
  out.cleared_count = cleared
  return out
elseif action == "trash_items" then
  if not main_inv or not main_inv.valid or not trash_inv or not trash_inv.valid then
    return { ok = false, reason = "inventory_unavailable" }
  end
  local list = {}
  if type(args.items) == "table" then
    if #args.items > 0 then
      list = args.items
    else
      for k, v in pairs(args.items) do
        if type(k) == "string" then
          list[#list + 1] = { name = k, count = tonumber(v) or 0 }
        end
      end
      table.sort(list, function(a, b) return tostring(a.name) < tostring(b.name) end)
    end
  end
  if #list == 0 then
    return { ok = false, reason = "missing_items", hint = "Pass `items: [{name, count}]` or `{item_name: count}` to move real backpack items into logistic trash slots." }
  end
  local trashed = {}
  local shortfalls = {}
  local total_moved = 0
  for _, row in ipairs(list) do
    local item_name = type(row) == "table" and row.name or nil
    local quality = type(row) == "table" and row.quality or "normal"
    local req_cnt = math.floor(tonumber(type(row) == "table" and row.count or 0) or 0)
    if type(item_name) == "string" and item_name ~= "" then
      local spec = { name = item_name, quality = quality }
      local have = main_inv.get_item_count(spec) or 0
      local want = (req_cnt <= 0) and have or math.min(req_cnt, have)
      if want <= 0 then
        shortfalls[#shortfalls + 1] = { name = item_name, requested = req_cnt, have = have, moved = 0, reason = "not_in_backpack" }
      else
        local inserted = trash_inv.insert({ name = item_name, count = want, quality = quality })
        if inserted > 0 then
          main_inv.remove({ name = item_name, count = inserted, quality = quality })
          trashed[item_name] = (trashed[item_name] or 0) + inserted
          total_moved = total_moved + inserted
        end
        if inserted < want then
          shortfalls[#shortfalls + 1] = { name = item_name, requested = want, moved = inserted, reason = "trash_inventory_full" }
        elseif req_cnt > 0 and want < req_cnt then
          shortfalls[#shortfalls + 1] = { name = item_name, requested = req_cnt, have = have, moved = inserted, reason = "insufficient_in_backpack" }
        end
      end
    end
  end
  local out = build_state()
  out.action = "trash_items"
  out.trashed = trashed
  out.total_trashed = total_moved
  if #shortfalls > 0 then
    out.shortfalls = MCP.arr(shortfalls)
  end
  if total_moved == 0 and #shortfalls > 0 then
    out.ok = false
  end
  return out
else
  MCP.err("unknown action '" .. action .. "' (expected: get, set, remove, clear, trash_items)")
end
