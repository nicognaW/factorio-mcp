-- One-shot factory health & bottleneck scan on a surface.
local s = MCP.surface(args)
local f = MCP.force(args)
local area = MCP.area(args, nil)
local max_samples = args.sample_limit or 8

-- 1. Stalled / non-working production machines
local prod_types = {
  "assembling-machine", "furnace", "mining-drill", "lab", "rocket-silo",
  "boiler", "generator", "reactor", "offshore-pump", "agricultural-tower", "fusion-reactor"
}
local status_names = {}
for k, v in pairs(defines.entity_status) do status_names[v] = k end
local ok_statuses = {
  [defines.entity_status.working] = true,
  [defines.entity_status.normal] = true,
  [defines.entity_status.full_burnt_result_output] = false,
}
if defines.entity_status.waiting_for_space_in_destination then
  ok_statuses[defines.entity_status.waiting_for_space_in_destination] = false
end

local flt = { force = f, type = prod_types }
if area then flt.area = area end
local ents = s.find_entities_filtered(flt)

local total_machines = #ents
local working = 0
local issues_by_status = {}
local samples_by_status = {}
local fx_marks = 0
local fx_x1, fx_y1, fx_x2, fx_y2 = nil, nil, nil, nil

local STATUS_CN = {
  no_fuel = "缺燃料",
  no_ingredients = "缺原料",
  no_input_fluid = "缺流体",
  full_output = "输出已满",
  waiting_for_space_in_destination = "输出堵塞",
  missing_science_packs = "缺科技包",
  no_research_in_progress = "未选科研",
  no_power = "断电",
  low_power = "电力不足",
  no_minable_resources = "矿已采尽",
  no_recipe = "未设配方",
  fluid_ingredient_shortage = "流体不足",
  item_ingredient_shortage = "原料不足",
  marked_for_deconstruction = "待拆除",
  disabled_by_control_behavior = "电路禁用",
}

for _, e in pairs(ents) do
  if args._stream_fx and not area then
    local p = e.position
    if not fx_x1 or p.x < fx_x1 then fx_x1 = p.x end
    if not fx_y1 or p.y < fx_y1 then fx_y1 = p.y end
    if not fx_x2 or p.x > fx_x2 then fx_x2 = p.x end
    if not fx_y2 or p.y > fx_y2 then fx_y2 = p.y end
  end
  local st = e.status
  if st == nil or ok_statuses[st] then
    working = working + 1
  else
    local sname = status_names[st] or tostring(st)
    issues_by_status[sname] = (issues_by_status[sname] or 0) + 1
    if args._stream_fx and fx_marks < 8 then
      fx_marks = fx_marks + 1
      local cn = STATUS_CN[sname] or sname
      MCP.fx_entity(s, f, e, "[AI] " .. cn, { r = 1.0, g = 0.62, b = 0.12, a = 0.96 }, 600)
    end
    local arr = samples_by_status[sname]
    if not arr then arr = {}; samples_by_status[sname] = arr end
    if #arr < max_samples then
      local rec = nil
      local rok, r = pcall(function() return e.get_recipe() end)
      if rok and r then rec = r.name end
      local fuel_n, out_items, fluids = nil, nil, nil
      pcall(function()
        local finv = e.get_fuel_inventory()
        if finv and finv.valid then
          local tot = 0
          for _, it in pairs(finv.get_contents()) do tot = tot + (it.count or 0) end
          fuel_n = tot
        end
      end)
      pcall(function()
        local inv = e.get_output_inventory()
        if inv and inv.valid then
          local c = MCP.contents(inv)
          if c and next(c) then out_items = c end
        end
      end)
      pcall(function()
        local fb = e.fluidbox
        if fb and #fb > 0 then
          local fl = {}
          for i = 1, #fb do
            local f = fb[i]
            if f and f.name then
              fl[f.name] = MCP.round((fl[f.name] or 0) + (f.amount or 0), 1)
            end
          end
          fluids = fl
        end
      end)
      arr[#arr + 1] = {
        name = e.name,
        unit_number = e.unit_number,
        position = MCP.P(e.position),
        recipe = rec,
        fuel_count = fuel_n,
        output_items = out_items,
        fluids = fluids,
      }
    end
  end
end

-- 2. Construction backlog (ghosts / deconstruction / upgrades)
local g_flt = { force = f, type = { "entity-ghost", "tile-ghost" } }
local d_flt = { force = f, to_be_deconstructed = true }
local u_flt = { force = f, to_be_upgraded = true }
if area then g_flt.area = area; d_flt.area = area; u_flt.area = area end
local backlog = {
  ghosts = s.count_entities_filtered(g_flt),
  to_be_deconstructed = s.count_entities_filtered(d_flt),
  to_be_upgraded = s.count_entities_filtered(u_flt),
}

-- 3. Damaged entities (< 85% HP)
local damaged = {}
local damaged_total = 0
local dmg_flt = { force = f }
if area then dmg_flt.area = area end
for _, e in pairs(s.find_entities_filtered(dmg_flt)) do
  local mh = e.max_health
  if mh and mh > 0 and e.health and e.health < mh * 0.85 then
    damaged_total = damaged_total + 1
    if #damaged < max_samples then
      damaged[#damaged + 1] = {
        name = e.name,
        position = MCP.P(e.position),
        health = MCP.round(e.health, 1),
        max_health = mh,
      }
    end
  end
end

-- 4. Stalled trains
local train_issues = {}
local state_names = {}
for k, v in pairs(defines.train_state) do state_names[v] = k end
for _, tr in pairs(game.train_manager.get_trains({ force = f, surface = s })) do
  if tr.state == defines.train_state.no_path
    or tr.state == defines.train_state.destination_full
    or tr.state == defines.train_state.no_schedule
  then
    if #train_issues < max_samples then
      local front = tr.front_stock
      train_issues[#train_issues + 1] = {
        id = tr.id,
        state = state_names[tr.state] or tostring(tr.state),
        position = front and MCP.P(front.position) or nil,
      }
    end
  end
end

-- 5. Power brownout check (sampling electric poles)
local power_warnings = {}
local seen_net = {}
local poles = s.find_entities_filtered({ force = f, type = "electric-pole", limit = 200 })
for _, pole in pairs(poles) do
  local nid = pole.electric_network_id
  if nid and not seen_net[nid] then
    seen_net[nid] = true
    local stats = pole.electric_network_statistics
    if stats then
      local prod, cons = 0, 0
      for name in pairs(stats.output_counts) do
        prod = prod + stats.get_flow_count({ name = name, category = "output", precision_index = defines.flow_precision_index.five_seconds })
      end
      for name in pairs(stats.input_counts) do
        cons = cons + stats.get_flow_count({ name = name, category = "input", precision_index = defines.flow_precision_index.five_seconds })
      end
      if cons > 0 and prod < cons * 0.95 then
        power_warnings[#power_warnings + 1] = {
          network_id = nid,
          satisfaction_pct = MCP.round((prod / cons) * 100, 1),
          position = MCP.P(pole.position),
        }
      end
    end
  end
end

local status_summary = {}
for k, count in pairs(issues_by_status) do
  status_summary[#status_summary + 1] = {
    status = k,
    count = count,
    samples = MCP.arr(samples_by_status[k] or {}),
  }
end
table.sort(status_summary, function(a, b) return a.count > b.count end)

if args._stream_fx then
  local fx_box = area
  if not fx_box and fx_x1 then
    fx_box = { { fx_x1 - 3, fx_y1 - 3 }, { fx_x2 + 3, fx_y2 + 3 } }
  end
  if fx_box then
    MCP.fx_area(s, f, fx_box, "[AI] 工厂健康体检", { r = 1.0, g = 0.7, b = 0.18, a = 0.95 }, 660)
  end
  MCP.fx_banner(f, string.format("[AI] 体检完成：运行 %d / 停机 %d / 受损 %d", working, total_machines - working, damaged_total), { r = 1.0, g = 0.78, b = 0.22, a = 0.96 }, 540)
end

return {
  surface = s.name,
  force = f.name,
  machines = {
    total = total_machines,
    working = working,
    stalled = total_machines - working,
    by_issue = MCP.arr(status_summary),
  },
  construction_backlog = backlog,
  damaged = {
    total = damaged_total,
    samples = MCP.arr(damaged),
  },
  stalled_trains = MCP.arr(train_issues),
  power_warnings = MCP.arr(power_warnings),
}
