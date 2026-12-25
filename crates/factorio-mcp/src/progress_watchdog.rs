//! Passive, zero-RCON-overhead macro-progress watchdog that detects slow progress /
//! busy-work stagnation (research idle, post-rocket-silo stall, unresolved P0 survival
//! crises, or long call streaks without macro milestones) and injects escalating
//! `_progress_pressure` directives into MCP tool responses.
//!
//! Strictly 100% zero-cheat / fair-play: only observes data already returned by legitimate
//! MCP tools and nudges the autonomous agent to stay focused on real progression.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PressureLevel {
    None = 0,
    Warning = 1,
    Escalated = 2,
    Critical = 3,
}

impl PressureLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "NONE",
            Self::Warning => "WARNING",
            Self::Escalated => "ESCALATED",
            Self::Critical => "CRITICAL",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ProgressWatchdog {
    started_at: Instant,
    last_macro_progress_at: Instant,
    calls_since_macro_progress: u64,
    calls_since_rocket_progress: u64,
    calls_since_last_emit: u64,
    last_emit_at: Option<Instant>,

    // Research stagnation state
    researched_count: Option<i64>,
    current_research: Option<String>,
    research_progress: f64,
    research_progress_last_moved_at: Option<Instant>,
    research_observed_stalled_secs: u64,
    stalled_research_packs: Vec<String>,
    alternative_research_techs: Vec<String>,
    active_labs: Option<i64>,
    total_labs: Option<i64>,
    missing_science_labs: i64,
    lab_utilization_degraded: bool,
    labs_degraded_since: Option<Instant>,
    research_idle_since: Option<Instant>,
    consecutive_research_idle_polls: u64,
    ready_pack_techs: Vec<String>,
    next_science_pack: Option<String>,

    // Rocket / Space-Age progression state
    silo_researched: bool,
    silo_count: i64,
    silo_ready_in_assembler: Option<String>,
    rocket_parts_total: i64,
    space_platforms_count: i64,
    rocket_next_milestone: Option<String>,
    rocket_missing_summary: Vec<String>,
    rocket_part_bottlenecks: Vec<String>,
    rocket_unbuilt_chains: Vec<String>,
    rocket_executable_next_step: Option<String>,
    rocket_stalled_since: Option<Instant>,

    // Persistent P0 survival crisis state
    no_fuel_boilers: i64,
    no_fuel_boiler_samples: Vec<String>,
    power_sat_pct: f64,
    boiler_fuel_deficit: Option<String>,
    disconnected_power_bridge_cmd: Option<String>,
    empty_turrets: i64,
    empty_turret_sample: Option<String>,
    low_ammo_unfed_turrets: i64,
    off_network_damaged: i64,
    off_network_damaged_sample: Option<String>,
    p0_crisis_since: Option<Instant>,

    // Channel E: Commute ping-pong waste tracker (6-minute rolling window) + chained walk marathon tracker
    recent_walks: VecDeque<(Instant, f64)>,
    recent_ops: VecDeque<(Instant, u64)>,
    consecutive_walk_calls: u64,
    consecutive_walk_tiles: f64,
    last_physical_work_at: Instant,
    calls_since_physical_work: u64,
    consecutive_empty_inspects: u64,
    consecutive_noop_blueprints: u64,
    consecutive_ai_status_polls: u64,

    // Channel F: Core raw-material foundation deficit tracker (iron/copper/ore/coal/steel + depleted drills)
    foundation_deficits: Vec<String>,
    severe_foundation_deficit: bool,
    top_foundation_deficit_item: Option<String>,
    depleted_drills: i64,
    foundation_deficit_since: Option<Instant>,

    // Channel G: Empty roboport network, bot fleet wipeout & hazard roboport suicide-bridges
    last_known_ghosts: i64,
    last_construction_bots: Option<i64>,
    bot_wipeout_from: Option<i64>,
    hazard_roboports: Vec<String>,
    empty_roboport_count: i64,
    empty_roboport_ghosts: i64,
    empty_roboport_unit: Option<i64>,
    empty_roboport_idle_bots_hint: Option<String>,
    empty_roboport_since: Option<Instant>,

    // Channel H: Immediate combat survival alert (AI Engineer actively taking damage / ambushed)
    under_attack_until: Option<Instant>,
    under_attack_detail: Option<String>,
    under_attack_retreat: Option<(f64, f64)>,

    // Channel H2: Base perimeter red alert (`alerts` tool reporting entity_under_attack / entity_destroyed)
    base_attack_until: Option<Instant>,
    base_attack_count: i64,
    base_destroyed_count: i64,
    base_attack_samples: Vec<String>,

    // Channel H3: High uncharted spawner pollution absorption (`audit_pollution` reporting >=5000/m outside charted chunks)
    uncharted_pollution_absorb_1m: f64,
    uncharted_pollution_since: Option<Instant>,
}

impl Default for ProgressWatchdog {
    fn default() -> Self {
        Self::new_at(Instant::now())
    }
}

impl ProgressWatchdog {
    pub fn new_at(now: Instant) -> Self {
        Self {
            started_at: now,
            last_macro_progress_at: now,
            calls_since_macro_progress: 0,
            calls_since_rocket_progress: 0,
            calls_since_last_emit: 0,
            last_emit_at: None,
            researched_count: None,
            current_research: None,
            research_progress: 0.0,
            research_progress_last_moved_at: None,
            research_observed_stalled_secs: 0,
            stalled_research_packs: Vec::new(),
            alternative_research_techs: Vec::new(),
            active_labs: None,
            total_labs: None,
            missing_science_labs: 0,
            lab_utilization_degraded: false,
            labs_degraded_since: None,
            research_idle_since: None,
            consecutive_research_idle_polls: 0,
            ready_pack_techs: Vec::new(),
            next_science_pack: None,
            silo_researched: false,
            silo_count: 0,
            silo_ready_in_assembler: None,
            rocket_parts_total: 0,
            space_platforms_count: 0,
            rocket_next_milestone: None,
            rocket_missing_summary: Vec::new(),
            rocket_part_bottlenecks: Vec::new(),
            rocket_unbuilt_chains: Vec::new(),
            rocket_executable_next_step: None,
            rocket_stalled_since: None,
            no_fuel_boilers: 0,
            no_fuel_boiler_samples: Vec::new(),
            power_sat_pct: 100.0,
            boiler_fuel_deficit: None,
            disconnected_power_bridge_cmd: None,
            empty_turrets: 0,
            empty_turret_sample: None,
            low_ammo_unfed_turrets: 0,
            off_network_damaged: 0,
            off_network_damaged_sample: None,
            p0_crisis_since: None,
            recent_walks: VecDeque::new(),
            recent_ops: VecDeque::new(),
            consecutive_walk_calls: 0,
            consecutive_walk_tiles: 0.0,
            last_physical_work_at: now,
            calls_since_physical_work: 0,
            consecutive_empty_inspects: 0,
            consecutive_noop_blueprints: 0,
            consecutive_ai_status_polls: 0,
            foundation_deficits: Vec::new(),
            severe_foundation_deficit: false,
            top_foundation_deficit_item: None,
            depleted_drills: 0,
            foundation_deficit_since: None,
            last_known_ghosts: 0,
            last_construction_bots: None,
            bot_wipeout_from: None,
            hazard_roboports: Vec::new(),
            empty_roboport_count: 0,
            empty_roboport_ghosts: 0,
            empty_roboport_unit: None,
            empty_roboport_idle_bots_hint: None,
            empty_roboport_since: None,
            under_attack_until: None,
            under_attack_detail: None,
            under_attack_retreat: None,
            base_attack_until: None,
            base_attack_count: 0,
            base_destroyed_count: 0,
            base_attack_samples: Vec::new(),
            uncharted_pollution_absorb_1m: 0.0,
            uncharted_pollution_since: None,
        }
    }

    fn mark_macro_progress(&mut self, now: Instant) {
        self.last_macro_progress_at = now;
        self.calls_since_macro_progress = 0;
        self.last_physical_work_at = now;
        self.calls_since_physical_work = 0;
    }

    fn is_non_counting_meta_tool(tool: &str) -> bool {
        matches!(
            tool,
            "factorio_status"
                | "list_surfaces"
                | "list_players"
                | "blueprint_catalog"
                | "recipe_info"
                | "search_prototypes"
                | "item_info"
                | "locale_lookup"
        )
    }

    /// Passively absorb real factory/research/rocket/power telemetry from any MCP tool response.
    pub fn observe(&mut self, tool: &str, val: &Value, now: Instant) {
        if !Self::is_non_counting_meta_tool(tool) {
            self.calls_since_macro_progress = self.calls_since_macro_progress.saturating_add(1);
            if self.silo_researched && self.rocket_next_milestone.as_deref() != Some("ROCKET_OPERATIONAL") {
                self.calls_since_rocket_progress = self.calls_since_rocket_progress.saturating_add(1);
            }
            self.calls_since_last_emit = self.calls_since_last_emit.saturating_add(1);
        }

        // 1. Research state (from `research_status` or `factory_snapshot`)
        if tool == "research_status" || tool == "factory_snapshot" {
            let r_obj = if tool == "factory_snapshot" {
                val.get("research")
            } else {
                Some(val)
            };
            if let Some(ro) = r_obj {
                // Only update when this is a full status payload (not single-tech lookup)
                let is_full = ro.get("researched_count").and_then(Value::as_i64).is_some()
                    || ro.get("current_research").is_some()
                    || ro.get("current").is_some();
                if is_full {
                    if let Some(done) = ro.get("researched_count").and_then(Value::as_i64) {
                        if let Some(prev) = self.researched_count
                            && done > prev
                        {
                            self.mark_macro_progress(now);
                        }
                        if done > 0 || self.researched_count.is_none() {
                            self.researched_count = Some(done);
                        }
                    }

                    let cur = ro
                        .get("current_research")
                        .or_else(|| ro.get("current"))
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(ToOwned::to_owned);
                    let prog = ro
                        .get("research_progress")
                        .or_else(|| ro.get("progress"))
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0);

                    if cur.is_some() {
                        let same_tech = cur == self.current_research;
                        if same_tech && prog >= self.research_progress + 0.015 {
                            self.mark_macro_progress(now);
                        }
                        if !same_tech || prog >= self.research_progress + 0.005 || self.research_progress_last_moved_at.is_none() {
                            self.research_progress_last_moved_at = Some(now);
                            self.research_observed_stalled_secs = 0;
                        }
                        if let Some(st_s) = ro.get("stalled_seconds").and_then(Value::as_f64) {
                            let s_u64 = st_s.max(0.0) as u64;
                            if same_tech && prog < self.research_progress + 0.005 {
                                self.research_observed_stalled_secs = self.research_observed_stalled_secs.max(s_u64);
                            } else {
                                self.research_observed_stalled_secs = s_u64;
                            }
                        }
                        self.current_research = cur;
                        self.research_progress = prog;
                        self.research_idle_since = None;
                        self.consecutive_research_idle_polls = 0;

                        if let Some(pd) = ro.get("pack_diagnosis").filter(|v| v.is_object()) {
                            self.active_labs = pd.get("active_labs").and_then(Value::as_i64);
                            self.total_labs = pd
                                .get("lab_count")
                                .or_else(|| pd.get("labs_total"))
                                .or_else(|| pd.get("total_labs"))
                                .and_then(Value::as_i64);
                            self.missing_science_labs = pd
                                .get("missing_pack_labs")
                                .or_else(|| pd.get("stalled_labs"))
                                .and_then(Value::as_i64)
                                .unwrap_or(0);
                            self.lab_utilization_degraded = pd
                                .get("lab_utilization_degraded")
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                            if self.lab_utilization_degraded || self.missing_science_labs >= 6 {
                                if self.labs_degraded_since.is_none() {
                                    self.labs_degraded_since = Some(now);
                                }
                            } else {
                                self.labs_degraded_since = None;
                            }
                            let mut packs: Vec<String> = pd
                                .get("bottleneck_packs")
                                .or_else(|| pd.get("missing_in_labs"))
                                .and_then(Value::as_array)
                                .map(|arr| {
                                    arr.iter()
                                        .filter_map(|it| {
                                            it.as_str()
                                                .or_else(|| it.get("name").and_then(Value::as_str))
                                                .or_else(|| it.get("pack").and_then(Value::as_str))
                                        })
                                        .take(3)
                                        .map(ToOwned::to_owned)
                                        .collect()
                                })
                                .unwrap_or_default();
                            if packs.is_empty()
                                && let Some(arr) = pd.get("unproduced_missing_packs").and_then(Value::as_array)
                            {
                                packs = arr
                                    .iter()
                                    .filter_map(Value::as_str)
                                    .take(3)
                                    .map(ToOwned::to_owned)
                                    .collect();
                            }
                            self.stalled_research_packs = packs;
                            self.alternative_research_techs = pd
                                .get("alternative_techs_without_bottleneck")
                                .and_then(Value::as_array)
                                .map(|arr| {
                                    arr.iter()
                                        .filter_map(|it| it.get("name").and_then(Value::as_str))
                                        .take(3)
                                        .map(ToOwned::to_owned)
                                        .collect()
                                })
                                .unwrap_or_default();
                        } else if tool == "factory_snapshot" {
                            let ms = val
                                .pointer("/factory/issues_by_status/missing_science_packs")
                                .and_then(Value::as_i64)
                                .unwrap_or(0);
                            self.missing_science_labs = ms;
                            if ms >= 6 {
                                if self.labs_degraded_since.is_none() {
                                    self.labs_degraded_since = Some(now);
                                }
                            } else if ms == 0 {
                                self.lab_utilization_degraded = false;
                                self.labs_degraded_since = None;
                                self.stalled_research_packs.clear();
                            }
                        }
                    } else {
                        self.current_research = None;
                        self.research_progress = 0.0;
                        self.research_progress_last_moved_at = None;
                        self.research_observed_stalled_secs = 0;
                        self.stalled_research_packs.clear();
                        self.alternative_research_techs.clear();
                        self.lab_utilization_degraded = false;
                        self.labs_degraded_since = None;
                        self.missing_science_labs = 0;
                        if self.research_idle_since.is_none() {
                            self.research_idle_since = Some(now);
                        }
                        if tool == "research_status" {
                            self.consecutive_research_idle_polls =
                                self.consecutive_research_idle_polls.saturating_add(1);
                        }
                    }

                    if let Some(arr) = ro
                        .get("researchable_with_current_packs")
                        .and_then(Value::as_array)
                    {
                        self.ready_pack_techs = arr
                            .iter()
                            .filter_map(|it| it.get("name").and_then(Value::as_str))
                            .take(4)
                            .map(ToOwned::to_owned)
                            .collect();
                    } else if tool == "research_status" {
                        self.ready_pack_techs.clear();
                    }

                    if let Some(np) = ro
                        .pointer("/next_science_pack_unlocks/0/pack")
                        .and_then(Value::as_str)
                    {
                        self.next_science_pack = Some(np.to_owned());
                    } else if tool == "research_status" && self.current_research.is_some() {
                        self.next_science_pack = None;
                    }
                }
            }
        }

        // 2. Rocket / Space-Age progression (from `factory_snapshot`, `factory_health_check`, `research_status`)
        if let Some(rp) = val.get("rocket_progression").filter(|v| v.is_object()) {
            let researched = rp
                .get("silo_researched")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if researched {
                let silo_cnt = rp.get("silo_count").and_then(Value::as_i64).unwrap_or(0);
                let plat_cnt = rp
                    .get("space_platforms_count")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                let parts_sum: i64 = rp
                    .get("silos")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|s| s.get("rocket_parts").and_then(Value::as_i64))
                            .sum()
                    })
                    .unwrap_or(0);
                let milestone = rp
                    .get("next_milestone")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned);

                if (self.silo_researched && silo_cnt > self.silo_count)
                    || (self.silo_researched && parts_sum > self.rocket_parts_total)
                    || (self.silo_researched && plat_cnt > self.space_platforms_count)
                {
                    self.mark_macro_progress(now);
                    self.calls_since_rocket_progress = 0;
                    self.rocket_stalled_since = None;
                }

                self.silo_researched = true;
                self.silo_count = silo_cnt;
                self.silo_ready_in_assembler = rp
                    .get("silo_ready_in_assembler")
                    .and_then(|sr| {
                        let u = sr.get("unit_number").and_then(Value::as_i64)?;
                        let x = sr.pointer("/position/x").and_then(Value::as_f64)?;
                        let y = sr.pointer("/position/y").and_then(Value::as_f64)?;
                        Some(format!("unit_number={u} at ({x:.1},{y:.1})"))
                    });
                self.rocket_parts_total = parts_sum;
                self.space_platforms_count = plat_cnt;
                self.rocket_next_milestone = milestone.clone();
                self.rocket_missing_summary = rp
                    .get("silo_missing_summary")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .take(5)
                            .map(ToOwned::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                self.rocket_part_bottlenecks = rp
                    .get("rocket_part_supply")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter(|r| r.get("bottleneck").and_then(Value::as_bool) == Some(true))
                            .filter_map(|r| r.get("name").and_then(Value::as_str))
                            .map(ToOwned::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                let mut unbuilt = Vec::new();
                for key in ["unbuilt_silo_chains", "unbuilt_part_chains"] {
                    if let Some(arr) = rp.get(key).and_then(Value::as_array) {
                        for it in arr.iter().filter_map(Value::as_str) {
                            if !unbuilt.iter().any(|s: &String| s == it) {
                                unbuilt.push(it.to_owned());
                            }
                        }
                    }
                }
                self.rocket_unbuilt_chains = unbuilt;
                self.rocket_executable_next_step = rp
                    .get("executable_next_step")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned);

                if milestone.as_deref() == Some("ROCKET_OPERATIONAL") {
                    self.rocket_stalled_since = None;
                } else if self.rocket_stalled_since.is_none() {
                    self.rocket_stalled_since = Some(now);
                }
            }
        }

        // 3. Persistent P0 survival crisis state (`power_networks`, `factory_health_check`, `factory_snapshot`)
        let extract_boiler_samples = |arr: Option<&Vec<Value>>| -> Vec<String> {
            arr.map(|items| {
                items
                    .iter()
                    .filter_map(|b| {
                        let x = b.pointer("/position/x").and_then(Value::as_f64)?;
                        let y = b.pointer("/position/y").and_then(Value::as_f64)?;
                        if let Some(u) = b.get("unit_number").and_then(Value::as_i64) {
                            Some(format!("({x:.1},{y:.1})#{u}"))
                        } else {
                            Some(format!("({x:.1},{y:.1})"))
                        }
                    })
                    .take(4)
                    .collect()
            })
            .unwrap_or_default()
        };
        let mut saw_survival = false;
        match tool {
            "power_networks" => {
                saw_survival = true;
                self.no_fuel_boilers = val
                    .get("no_fuel_boiler_count")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                let mut samples = extract_boiler_samples(val.get("stalled_boilers").and_then(Value::as_array));
                if samples.is_empty() {
                    samples = extract_boiler_samples(
                        val.pointer("/boiler_health/low_fuel_samples")
                            .and_then(Value::as_array),
                    );
                }
                if !samples.is_empty() || self.no_fuel_boilers == 0 {
                    self.no_fuel_boiler_samples = samples;
                }
                let sat = val
                    .get("primary_network_satisfaction")
                    .or_else(|| val.get("active_min_satisfaction"))
                    .and_then(Value::as_f64)
                    .unwrap_or(1.0);
                self.power_sat_pct = (sat * 100.0).clamp(0.0, 100.0);
                self.boiler_fuel_deficit = val
                    .pointer("/fuel_supply_deficits/0")
                    .and_then(|d| {
                        let it = d.get("item").and_then(Value::as_str)?;
                        let p = d.get("prod_1m").and_then(Value::as_f64).unwrap_or(0.0);
                        let c = d.get("cons_1m").and_then(Value::as_f64).unwrap_or(0.0);
                        Some(format!("{it} {p:.0}/{c:.0}/m"))
                    });
                self.disconnected_power_bridge_cmd = val
                    .pointer("/disconnected_bridges/0/exact_fix_cmd")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned);
            }
            "factory_health_check" => {
                saw_survival = true;
                self.no_fuel_boilers = val
                    .pointer("/machines/no_fuel_boilers")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                let samples = extract_boiler_samples(
                    val.pointer("/machines/stalled_boilers")
                        .or_else(|| val.get("stalled_boilers"))
                        .and_then(Value::as_array),
                );
                if !samples.is_empty() || self.no_fuel_boilers == 0 {
                    self.no_fuel_boiler_samples = samples;
                }
                self.empty_turrets = val
                    .pointer("/empty_turrets/total")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                self.empty_turret_sample = if self.empty_turrets > 0 {
                    val.pointer("/empty_turrets/samples/0/position")
                        .and_then(|p| Some(format!("({:.0},{:.0})", p.get("x")?.as_f64()?, p.get("y")?.as_f64()?)))
                } else {
                    None
                };
                self.low_ammo_unfed_turrets = val
                    .pointer("/low_ammo_turrets/unfed_total")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                self.off_network_damaged = val
                    .pointer("/damaged/off_network_total")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                self.off_network_damaged_sample = if self.off_network_damaged > 0 {
                    val.pointer("/damaged/samples")
                        .and_then(Value::as_array)
                        .and_then(|arr| {
                            arr.iter()
                                .find(|d| d.get("outside_roboport_coverage").and_then(Value::as_bool) == Some(true))
                                .or_else(|| arr.first())
                        })
                        .and_then(|d| {
                            let x = d.pointer("/position/x").and_then(Value::as_f64)?;
                            let y = d.pointer("/position/y").and_then(Value::as_f64)?;
                            let nm = d.get("name").and_then(Value::as_str).unwrap_or("entity");
                            Some(format!("{nm}@({x:.1},{y:.1})"))
                        })
                } else {
                    None
                };
                if let Some(rd) = val.get("research_diagnosis").filter(|v| v.is_object()) {
                    self.active_labs = rd.get("active_labs").and_then(Value::as_i64);
                    self.total_labs = rd
                        .get("lab_count")
                        .or_else(|| rd.get("labs_total"))
                        .or_else(|| rd.get("total_labs"))
                        .and_then(Value::as_i64);
                    self.missing_science_labs = rd
                        .get("missing_pack_labs")
                        .or_else(|| rd.get("stalled_labs"))
                        .and_then(Value::as_i64)
                        .unwrap_or(0);
                    self.lab_utilization_degraded = rd
                        .get("lab_utilization_degraded")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    if self.lab_utilization_degraded || self.missing_science_labs >= 6 {
                        if self.labs_degraded_since.is_none() {
                            self.labs_degraded_since = Some(now);
                        }
                    } else {
                        self.labs_degraded_since = None;
                    }
                    let packs: Vec<String> = rd
                        .get("bottleneck_packs")
                        .or_else(|| rd.get("missing_in_labs"))
                        .and_then(Value::as_array)
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|it| {
                                    it.as_str()
                                        .or_else(|| it.get("name").and_then(Value::as_str))
                                        .or_else(|| it.get("pack").and_then(Value::as_str))
                                })
                                .take(3)
                                .map(ToOwned::to_owned)
                                .collect()
                        })
                        .unwrap_or_default();
                    if !packs.is_empty() || !self.lab_utilization_degraded {
                        self.stalled_research_packs = packs;
                    }
                }
                if let Some(pws) = val.get("power_warnings").and_then(Value::as_array) {
                    let has_brownout = pws.iter().any(|w| {
                        matches!(
                            w.get("reason").and_then(Value::as_str),
                            Some("brownout" | "power_collapse")
                        )
                    });
                    if !has_brownout {
                        self.power_sat_pct = 100.0;
                    } else if self.power_sat_pct >= 95.0 {
                        self.power_sat_pct = 80.0;
                    }
                    self.boiler_fuel_deficit = pws
                        .iter()
                        .find(|w| w.get("reason").and_then(Value::as_str) == Some("fuel_supply_deficit"))
                        .and_then(|w| w.get("hint").and_then(Value::as_str))
                        .map(|s| s.chars().take(64).collect());
                }
            }
            "factory_snapshot" => {
                saw_survival = true;
                self.no_fuel_boilers = val
                    .pointer("/factory/no_fuel_boilers")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                self.empty_turrets = val
                    .pointer("/factory/empty_turrets_count")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                if let Some(sat) = val
                    .pointer("/economy/power/primary_network_satisfaction")
                    .or_else(|| val.pointer("/economy/power/min_satisfaction"))
                    .and_then(Value::as_f64)
                {
                    self.power_sat_pct = (sat * 100.0).clamp(0.0, 100.0);
                }
                self.boiler_fuel_deficit = val
                    .pointer("/economy/power/fuel_supply_deficit")
                    .and_then(|d| {
                        let it = d.get("item").and_then(Value::as_str)?;
                        let p = d.get("prod_1m").and_then(Value::as_f64).unwrap_or(0.0);
                        let c = d.get("cons_1m").and_then(Value::as_f64).unwrap_or(0.0);
                        Some(format!("{it} {p:.0}/{c:.0}/m"))
                    });
            }
            "ai_research" => {
                if val.get("ok").and_then(Value::as_bool) == Some(true)
                    && let Some(cr) = val.get("current_research").and_then(Value::as_str)
                    && !cr.is_empty()
                {
                    self.current_research = Some(cr.to_owned());
                    self.research_idle_since = None;
                    self.consecutive_research_idle_polls = 0;
                }
            }
            _ => {}
        }

        if saw_survival {
            let p0_active = self.no_fuel_boilers > 0
                || self.power_sat_pct < 95.0
                || self.empty_turrets > 0
                || self.off_network_damaged > 0
                || self.boiler_fuel_deficit.is_some();
            if p0_active {
                if self.p0_crisis_since.is_none() {
                    self.p0_crisis_since = Some(now);
                }
            } else {
                self.p0_crisis_since = None;
            }
        }

        // 4. Channel E: Track walk trips vs productive ops over a 6-minute rolling window
        let win = Duration::from_secs(360);
        while let Some((ts, _)) = self.recent_walks.front() {
            if now.saturating_duration_since(*ts) > win {
                self.recent_walks.pop_front();
            } else {
                break;
            }
        }
        while let Some((ts, _)) = self.recent_ops.front() {
            if now.saturating_duration_since(*ts) > win {
                self.recent_ops.pop_front();
            } else {
                break;
            }
        }
        if tool == "ai_walk_to" {
            let d = val
                .get("walk_distance_tiles")
                .or_else(|| val.get("distance"))
                .and_then(Value::as_f64)
                .unwrap_or(18.0);
            if d >= 6.0 {
                self.recent_walks.push_back((now, d));
                self.consecutive_walk_calls = self.consecutive_walk_calls.saturating_add(1);
                self.consecutive_walk_tiles += d;
            }
        } else if let Some(aw) = val.get("auto_walk_cost") {
            let d = aw.get("tiles").and_then(Value::as_f64).unwrap_or(0.0);
            if d >= 6.0 {
                self.recent_walks.push_back((now, d));
            }
        }
        let is_zero_bot_planner_order = matches!(
            tool,
            "ai_build_blueprint" | "ai_place_ghosts" | "ai_order_deconstruct" | "ai_order_upgrade"
        ) && val.get("empty_roboport_warning").and_then(Value::as_bool) == Some(true);
        let prod_ops: u64 = if is_zero_bot_planner_order {
            // Issuing ghost blueprints / deconstruct / upgrade orders into a 0-construction-bot network
            // creates NO physical progress on the map — do not let it reset spin-loop / empty-bot pressure!
            0
        } else {
            match tool {
                "ai_place" => {
                    if let Some(n) = val.get("placed_count").and_then(Value::as_u64) {
                        n
                    } else if val.get("ok").and_then(Value::as_bool) == Some(false) {
                        0
                    } else {
                        1
                    }
                }
                "ai_build_blueprint" => {
                    val.get("placed_count").and_then(Value::as_u64).unwrap_or(0)
                        + val.get("ghosts_placed").and_then(Value::as_u64).unwrap_or(0)
                        + val.get("wires_connected").and_then(Value::as_u64).unwrap_or(0)
                }
                "ai_place_ghosts" => {
                    val.get("ghosts_placed").and_then(Value::as_u64).unwrap_or(0)
                        + val.get("wires_connected").and_then(Value::as_u64).unwrap_or(0)
                }
                "ai_mine" | "ai_configure" | "ai_rotate" | "ai_wire" | "ai_repair" | "ai_transfer"
                | "ai_flush_belt" | "ai_clear_area" | "ai_maintenance_sweep" | "ai_fetch_items"
                | "ai_craft" | "ai_order_deconstruct" | "ai_order_upgrade" | "ai_research" => {
                    if val.get("ok").and_then(Value::as_bool) == Some(false) {
                        0
                    } else {
                        1
                    }
                }
                "code_mode" => val.get("calls_executed").and_then(Value::as_u64).unwrap_or(3).max(1),
                _ => 0,
            }
        };
        if prod_ops > 0 {
            self.recent_ops.push_back((now, prod_ops));
            self.consecutive_walk_calls = 0;
            self.consecutive_walk_tiles = 0.0;
            self.last_physical_work_at = now;
            self.calls_since_physical_work = 0;
            self.consecutive_empty_inspects = 0;
            self.consecutive_noop_blueprints = 0;
            self.consecutive_ai_status_polls = 0;
        } else if !Self::is_non_counting_meta_tool(tool) {
            self.calls_since_physical_work = self.calls_since_physical_work.saturating_add(1);
            if tool == "ai_status" {
                self.consecutive_ai_status_polls = self.consecutive_ai_status_polls.saturating_add(1);
            } else {
                self.consecutive_ai_status_polls = 0;
            }
            if tool == "inspect_entity" {
                let total_cnt = val.get("count").and_then(Value::as_u64).unwrap_or(1);
                let found_cnt = val.get("found_count").and_then(Value::as_u64);
                let missing_cnt = val.get("missing_count").and_then(Value::as_u64).unwrap_or(0);
                let is_empty_or_mostly_missing = found_cnt == Some(0)
                    || val.get("found").and_then(Value::as_bool) == Some(false)
                    || (missing_cnt > 0
                        && found_cnt.is_some_and(|fc| fc * 2 < total_cnt));
                if is_empty_or_mostly_missing {
                    self.consecutive_empty_inspects = self.consecutive_empty_inspects.saturating_add(1);
                } else {
                    self.consecutive_empty_inspects = 0;
                }
            } else if tool == "ai_build_blueprint" {
                self.consecutive_noop_blueprints = self.consecutive_noop_blueprints.saturating_add(1);
            }
        }

        // 5. Channel F & G: Core raw-material/ore foundation deficits, depleted drills & empty roboport network
        let mut saw_foundation = false;
        let collect_core_deficits = |arr: &[Value]| -> (Vec<String>, bool, Option<String>) {
            let mut defs = Vec::new();
            let mut severe = false;
            let mut worst_net = 0.0f64;
            let mut worst_item: Option<String> = None;
            for it in arr {
                let nm = it.get("name").and_then(Value::as_str).unwrap_or("");
                let (thresh, sev_thresh) = match nm {
                    "coal" => (Some(-10.0), -25.0),
                    "iron-plate" | "copper-plate" | "steel-plate" => (Some(-30.0), -75.0),
                    "iron-ore" | "copper-ore" => (Some(-40.0), -90.0),
                    _ => (None, -9999.0),
                };
                if let Some(th) = thresh {
                    let p = it
                        .get("produced_per_min")
                        .or_else(|| it.get("prod_1m"))
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0);
                    let c = it
                        .get("consumed_per_min")
                        .or_else(|| it.get("cons_1m"))
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0);
                    let net = it.get("net_per_min").and_then(Value::as_f64).unwrap_or(p - c);
                    let total_collapse = matches!(nm, "iron-plate" | "copper-plate" | "coal")
                        && p <= 5.0
                        && c >= 10.0
                        && net <= -5.0;
                    if total_collapse {
                        defs.push(format!("{nm} COLLAPSED ({p:.0} prod, {net:.0}/m)"));
                        severe = true;
                        if net - 100.0 < worst_net {
                            worst_net = net - 100.0;
                            worst_item = Some(nm.to_owned());
                        }
                    } else if net <= th {
                        defs.push(format!("{nm} {net:.0}/m"));
                        if net <= sev_thresh {
                            severe = true;
                        }
                        if net < worst_net {
                            worst_net = net;
                            worst_item = Some(nm.to_owned());
                        }
                    }
                }
            }
            (defs, severe, worst_item)
        };
        if tool == "production_stats" {
            let (defs, sev, top) = val
                .get("items")
                .and_then(Value::as_array)
                .map(|a| collect_core_deficits(a))
                .unwrap_or_default();
            self.foundation_deficits = defs;
            self.severe_foundation_deficit = sev;
            self.top_foundation_deficit_item = top;
            saw_foundation = true;
        } else if tool == "factory_health_check" {
            self.depleted_drills = val
                .pointer("/machines/by_issue")
                .and_then(Value::as_array)
                .and_then(|arr| {
                    arr.iter()
                        .find(|r| r.get("status").and_then(Value::as_str) == Some("no_minable_resources"))
                        .and_then(|r| r.get("count").and_then(Value::as_i64))
                })
                .unwrap_or(0);
            if let Some(g) = val
                .pointer("/construction_backlog/ghosts")
                .or_else(|| val.pointer("/backlog/ghosts"))
                .and_then(Value::as_i64)
            {
                self.last_known_ghosts = g;
            }
            if let Some(ern) = val.get("empty_roboport_network").filter(|v| v.is_object()) {
                self.empty_roboport_count = ern.get("roboports").and_then(Value::as_i64).unwrap_or(0);
                let g = ern
                    .get("pending_ghosts")
                    .and_then(Value::as_i64)
                    .unwrap_or(self.last_known_ghosts);
                self.last_known_ghosts = g;
                self.empty_roboport_ghosts = g;
                self.empty_roboport_unit = ern.pointer("/sample_roboport/unit_number").and_then(Value::as_i64);
                if self.empty_roboport_since.is_none() {
                    self.empty_roboport_since = Some(now);
                }
            } else {
                self.empty_roboport_count = 0;
                self.empty_roboport_ghosts = 0;
                self.empty_roboport_unit = None;
                self.empty_roboport_idle_bots_hint = None;
                self.empty_roboport_since = None;
            }
            saw_foundation = true;
        } else if tool == "logistic_networks" {
            let mut rp = val.get("total_roboports").and_then(Value::as_i64).unwrap_or(0);
            let mut cb = val
                .get("total_construction_robots")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            if rp == 0
                && cb == 0
                && let Some(nets) = val.get("networks").and_then(Value::as_array)
            {
                for n in nets {
                    rp += n
                        .get("cells_count")
                        .or_else(|| n.get("roboports"))
                        .and_then(Value::as_i64)
                        .or_else(|| n.get("cells").and_then(Value::as_array).map(|a| a.len() as i64))
                        .unwrap_or(0);
                    cb += n
                        .get("all_construction_robots")
                        .or_else(|| n.get("construction_robots"))
                        .or_else(|| n.pointer("/robots/construction_total"))
                        .and_then(Value::as_i64)
                        .unwrap_or(0);
                }
            }
            if let Some(pg) = val
                .get("pending_ghosts")
                .or_else(|| val.pointer("/empty_roboport_warning/pending_ghosts"))
                .and_then(Value::as_i64)
            {
                self.last_known_ghosts = pg;
            }
            self.hazard_roboports = val
                .get("hazard_roboports")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|h| {
                            let x = h.pointer("/position/x").and_then(Value::as_f64)?;
                            let y = h.pointer("/position/y").and_then(Value::as_f64)?;
                            let u = h.get("unit_number").and_then(Value::as_i64);
                            Some(if let Some(uid) = u {
                                format!("({x:.0},{y:.0})#{uid}")
                            } else {
                                format!("({x:.0},{y:.0})")
                            })
                        })
                        .take(3)
                        .collect()
                })
                .unwrap_or_default();
            if cb == 0 && self.last_construction_bots.unwrap_or(0) >= 10 {
                self.bot_wipeout_from = self.last_construction_bots;
            } else if cb > 0 {
                self.bot_wipeout_from = None;
            }
            if rp > 0 || cb > 0 {
                self.last_construction_bots = Some(cb);
            }
            if cb > 0 || rp == 0 {
                self.empty_roboport_count = 0;
                self.empty_roboport_ghosts = 0;
                self.empty_roboport_unit = None;
                self.empty_roboport_idle_bots_hint = None;
                self.empty_roboport_since = None;
            } else {
                self.empty_roboport_count = rp;
                self.empty_roboport_ghosts = self.last_known_ghosts;
                if let Some(u) = val
                    .pointer("/empty_roboport_warning/sample_roboport/unit_number")
                    .and_then(Value::as_i64)
                {
                    self.empty_roboport_unit = Some(u);
                }
                let bp_b = val
                    .pointer("/empty_roboport_warning/idle_construction_robots_found/in_backpack")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                let ch_b = val
                    .pointer("/empty_roboport_warning/idle_construction_robots_found/in_chests")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                self.empty_roboport_idle_bots_hint = if bp_b > 0 {
                    Some(format!("{bp_b} construction-robot(s) ALREADY in backpack"))
                } else if ch_b > 0 {
                    Some(format!("{ch_b} idle construction-robot(s) found in chests"))
                } else {
                    None
                };
                if self.empty_roboport_since.is_none() {
                    self.empty_roboport_since = Some(now);
                }
            }
        } else if tool == "factory_snapshot" {
            self.depleted_drills = val
                .pointer("/factory/issues_by_status/no_minable_resources")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            if let Some(top) = val.pointer("/economy/top_items_1m").and_then(Value::as_array) {
                let (defs, sev, top_item) = collect_core_deficits(top);
                if !defs.is_empty() || !top.is_empty() {
                    self.foundation_deficits = defs;
                    self.severe_foundation_deficit = sev;
                    self.top_foundation_deficit_item = top_item;
                }
            }
            if let Some(g) = val.pointer("/factory/ghosts").and_then(Value::as_i64) {
                self.last_known_ghosts = g;
                if self.empty_roboport_count > 0 {
                    self.empty_roboport_ghosts = g;
                }
            }
            if let Some(ern) = val
                .pointer("/factory/empty_roboport_network")
                .filter(|v| v.is_object())
            {
                self.empty_roboport_count = ern.get("roboports").and_then(Value::as_i64).unwrap_or(0);
                let g = ern
                    .get("pending_ghosts")
                    .and_then(Value::as_i64)
                    .unwrap_or(self.last_known_ghosts);
                self.last_known_ghosts = g;
                self.empty_roboport_ghosts = g;
                self.empty_roboport_unit = ern.pointer("/sample_roboport/unit_number").and_then(Value::as_i64);
                if self.empty_roboport_since.is_none() {
                    self.empty_roboport_since = Some(now);
                }
            }
            saw_foundation = true;
        } else if matches!(
            tool,
            "ai_build_blueprint" | "ai_place_ghosts" | "ai_order_deconstruct" | "ai_order_upgrade"
        ) {
            if let Some(cov) = val.get("construction_coverage").filter(|v| v.is_object()) {
                let covered = cov.get("covered").and_then(Value::as_bool).unwrap_or(false);
                let cb = cov.get("construction_robots").and_then(Value::as_i64).unwrap_or(0);
                let rp = cov.get("roboport_cells").and_then(Value::as_i64).unwrap_or(0);
                if cb > 0 {
                    self.last_construction_bots = Some(cb);
                    self.empty_roboport_count = 0;
                    self.empty_roboport_ghosts = 0;
                    self.empty_roboport_since = None;
                } else if covered
                    && rp > 0
                    && (val.get("empty_roboport_warning").and_then(Value::as_bool) == Some(true)
                        || val.get("ghosts_placed").and_then(Value::as_i64).unwrap_or(0) > 0
                        || val.get("ordered_count").and_then(Value::as_i64).unwrap_or(0) > 0)
                {
                    let delta = val
                        .get("ghosts_placed")
                        .or_else(|| val.get("ordered_count"))
                        .and_then(Value::as_i64)
                        .unwrap_or(0);
                    self.empty_roboport_count = self.empty_roboport_count.max(rp);
                    self.last_known_ghosts = self.last_known_ghosts.saturating_add(delta).max(10);
                    self.empty_roboport_ghosts = self.empty_roboport_ghosts.max(self.last_known_ghosts);
                    if self.empty_roboport_since.is_none() {
                        self.empty_roboport_since = Some(now);
                    }
                }
            }
        }
        if saw_foundation {
            if !self.foundation_deficits.is_empty() || self.depleted_drills >= 15 {
                if self.foundation_deficit_since.is_none() {
                    self.foundation_deficit_since = Some(now);
                }
            } else {
                self.foundation_deficit_since = None;
            }
        }

        // 6. Channel H: Immediate combat survival alert (AI Engineer under attack / taking damage)
        if tool == "ai_status" {
            if val.get("under_attack").and_then(Value::as_bool) == Some(true) {
                let hp = val.get("health").and_then(Value::as_f64).unwrap_or(0.0);
                let max_hp = val.get("max_health").and_then(Value::as_f64).unwrap_or(250.0);
                self.under_attack_until = Some(now + Duration::from_secs(25));
                self.under_attack_detail = Some(format!("AI Engineer taking enemy damage (hp {hp:.0}/{max_hp:.0})"));
                self.under_attack_retreat = val
                    .pointer("/combat_alert/retreat_position")
                    .and_then(|rp| Some((rp.get("x")?.as_f64()?, rp.get("y")?.as_f64()?)));
            } else if let (Some(hp), Some(max_hp)) = (
                val.get("health").and_then(Value::as_f64),
                val.get("max_health").and_then(Value::as_f64),
            ) && hp >= max_hp - 0.5
            {
                self.under_attack_until = None;
                self.under_attack_detail = None;
                self.under_attack_retreat = None;
            }
        } else if tool == "ai_walk_to" {
            let ab = val
                .get("aborted_reason")
                .or_else(|| val.get("reason"))
                .and_then(Value::as_str);
            if matches!(ab, Some("took_damage" | "enemy_proximity_brake")) {
                let hp = val.get("health").and_then(Value::as_f64).unwrap_or(200.0);
                self.under_attack_until = Some(now + Duration::from_secs(20));
                self.under_attack_detail = Some(format!(
                    "ai_walk_to aborted by {} (hp {hp:.0})",
                    ab.unwrap_or("combat")
                ));
                self.under_attack_retreat = val
                    .get("retreat_position")
                    .and_then(|rp| Some((rp.get("x")?.as_f64()?, rp.get("y")?.as_f64()?)));
            }
        } else if tool == "alerts" {
            let atk = val
                .pointer("/by_type/entity_under_attack")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let dst = val
                .pointer("/by_type/entity_destroyed")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            if atk > 0 || dst > 0 {
                self.base_attack_until = Some(now + Duration::from_secs(75));
                self.base_attack_count = atk;
                self.base_destroyed_count = dst;
                let mut samples = Vec::new();
                if let Some(arr) = val.get("alerts").and_then(Value::as_array) {
                    for al in arr {
                        let t = al.get("type").and_then(Value::as_str).unwrap_or("");
                        if matches!(t, "entity_under_attack" | "entity_destroyed")
                            && let (Some(x), Some(y)) = (
                                al.pointer("/position/x").and_then(Value::as_f64),
                                al.pointer("/position/y").and_then(Value::as_f64),
                            )
                        {
                            let ent = al.get("entity").and_then(Value::as_str).unwrap_or("entity");
                            let tag = format!("{ent}@({x:.0},{y:.0})");
                            if !samples.contains(&tag) {
                                samples.push(tag);
                                if samples.len() >= 3 {
                                    break;
                                }
                            }
                        }
                    }
                }
                self.base_attack_samples = samples;
            } else if val.get("total").is_some() {
                self.base_attack_until = None;
                self.base_attack_count = 0;
                self.base_destroyed_count = 0;
                self.base_attack_samples.clear();
            }
        } else if tool == "audit_pollution" {
            let dst = val
                .get("active_destroyed_alerts_count")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let tot = val
                .get("active_attack_alerts_count")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let atk = (tot - dst).max(0);
            if atk > 0 || dst > 0 {
                self.base_attack_until = Some(now + Duration::from_secs(75));
                self.base_attack_count = self.base_attack_count.max(atk);
                self.base_destroyed_count = self.base_destroyed_count.max(dst);
                if let Some(zones) = val.get("active_attack_zones").and_then(Value::as_array) {
                    let mut samples = Vec::new();
                    for z in zones.iter().take(3) {
                        if let (Some(x), Some(y)) = (
                            z.pointer("/position/x").and_then(Value::as_f64),
                            z.pointer("/position/y").and_then(Value::as_f64),
                        ) {
                            let k = z.get("kind").and_then(Value::as_str).unwrap_or("attack");
                            samples.push(format!("{k}@({x:.0},{y:.0})"));
                        }
                    }
                    if !samples.is_empty() {
                        self.base_attack_samples = samples;
                    }
                }
            }
            let unch_abs = val
                .get("uncharted_spawners_absorbing_pollution")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let abs_1m = val
                .pointer("/pollution/spawner_absorption_1m")
                .or_else(|| val.get("spawner_absorption_1m"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            if unch_abs && abs_1m >= 5000.0 {
                self.uncharted_pollution_absorb_1m = abs_1m;
                if self.uncharted_pollution_since.is_none() {
                    self.uncharted_pollution_since = Some(now);
                }
            } else {
                self.uncharted_pollution_absorb_1m = 0.0;
                self.uncharted_pollution_since = None;
            }
        }
    }

    /// Evaluate stagnation severity and return an escalating `_progress_pressure` object when
    /// the cadence gate allows injection.
    pub fn maybe_pressure(&mut self, tool: &str, now: Instant) -> Option<Value> {
        if Self::is_non_counting_meta_tool(tool) {
            return None;
        }

        let mut level = PressureLevel::None;
        let mut blockers: Vec<String> = Vec::new();
        let mut required_action: Option<String> = None;

        // Channel H (highest urgency): AI Engineer actively taking damage / ambushed!
        if let Some(until) = self.under_attack_until {
            if now < until {
                level = PressureLevel::Critical;
                let detail = self
                    .under_attack_detail
                    .as_deref()
                    .unwrap_or("AI Engineer under attack");
                blockers.push(format!(
                    "AI_ENGINEER_UNDER_ATTACK: {detail} — STOP read-only scanning and retreat to safety NOW!"
                ));
                required_action = Some(if let Some((rx, ry)) = self.under_attack_retreat {
                    format!("Retreat immediately via ai_walk_to(x={rx:.1}, y={ry:.1}, avoid_enemy_detour=false) or back to turret cover before resuming work!")
                } else {
                    "Retreat immediately toward base turret cover via ai_walk_to(...) and do NOT stand idle in spitter range!".into()
                });
            } else {
                self.under_attack_until = None;
                self.under_attack_detail = None;
                self.under_attack_retreat = None;
            }
        }

        // Channel H2: Active perimeter red alert (`entity_under_attack` / `entity_destroyed`)
        if let Some(until) = self.base_attack_until {
            if now < until && (self.base_attack_count > 0 || self.base_destroyed_count > 0) {
                let lv = if self.base_destroyed_count > 0 || self.base_attack_count >= 2 {
                    PressureLevel::Critical
                } else {
                    PressureLevel::Escalated
                };
                level = level.max(lv);
                let loc = if self.base_attack_samples.is_empty() {
                    String::new()
                } else {
                    format!(" at [{}]", self.base_attack_samples.join(", "))
                };
                blockers.push(format!(
                    "BASE_UNDER_ATTACK: {} entity(s) under attack, {} destroyed{loc} — preempt belt/mall side-quests and reinforce/repair that perimeter NOW!",
                    self.base_attack_count, self.base_destroyed_count
                ));
                if required_action.is_none() {
                    required_action = Some(format!(
                        "Preempt non-urgent work and respond to active perimeter red alert{loc}: reinforce turrets/ammo & repair via ai_maintenance_sweep(min_turret_ammo=10, repair_health_ratio=0.99) or turret placement!"
                    ));
                }
            } else {
                self.base_attack_until = None;
                self.base_attack_count = 0;
                self.base_destroyed_count = 0;
                self.base_attack_samples.clear();
            }
        }

        // Channel H3: High uncharted spawner pollution absorption (>=5000/m outside radar coverage)
        if let Some(since) = self.uncharted_pollution_since
            && self.uncharted_pollution_absorb_1m >= 5000.0
        {
            let secs = now.saturating_duration_since(since).as_secs();
            let extreme = self.uncharted_pollution_absorb_1m >= 12000.0;
            let lv = if (extreme && secs >= 180) || secs >= 420 {
                PressureLevel::Escalated
            } else if extreme || secs >= 120 {
                PressureLevel::Warning
            } else {
                PressureLevel::None
            };
            if lv != PressureLevel::None {
                level = level.max(lv);
                blockers.push(format!(
                    "UNCHARTED_POLLUTION_RAID_RISK ({:.0}/m absorbed by uncharted nests): place perimeter radar(s) on your outer edges to expose encroaching nests and fortify turrets before large waves strike!",
                    self.uncharted_pollution_absorb_1m
                ));
                if required_action.is_none() {
                    required_action = Some(
                        "Place radar(s) along outer polluted perimeter edges (with turret cover) to reveal uncharted spawners absorbing pollution before raids hit.".into(),
                    );
                }
            }
        }

        // Channel A: Persistent P0 survival crisis (boilers out of fuel / brownout / empty turrets)
        if let Some(since) = self.p0_crisis_since {
            let secs = now.saturating_duration_since(since).as_secs();
            let severe_fuel_or_defense_crisis = self.no_fuel_boilers >= 3
                || (self.no_fuel_boilers > 0 && self.boiler_fuel_deficit.is_some())
                || self.empty_turrets >= 5;
            let lv = if severe_fuel_or_defense_crisis {
                if secs >= 240 {
                    PressureLevel::Critical
                } else if secs >= 90 {
                    PressureLevel::Escalated
                } else if secs >= 30 {
                    PressureLevel::Warning
                } else {
                    PressureLevel::None
                }
            } else if secs >= 480 {
                PressureLevel::Critical
            } else if secs >= 240 {
                PressureLevel::Escalated
            } else if secs >= 90 {
                PressureLevel::Warning
            } else {
                PressureLevel::None
            };
            if lv != PressureLevel::None {
                level = level.max(lv);
                let mut parts = Vec::new();
                if self.no_fuel_boilers > 0 {
                    if self.no_fuel_boiler_samples.is_empty() {
                        parts.push(format!("{} boiler(s) out of fuel", self.no_fuel_boilers));
                    } else {
                        parts.push(format!(
                            "{} boiler(s) out of fuel at [{}]",
                            self.no_fuel_boilers,
                            self.no_fuel_boiler_samples.join(", ")
                        ));
                    }
                }
                if self.power_sat_pct < 95.0 {
                    parts.push(format!("power brownout {:.0}%", self.power_sat_pct));
                }
                if let Some(ref fd) = self.boiler_fuel_deficit {
                    parts.push(format!("boiler fuel deficit ({fd})"));
                }
                if self.empty_turrets > 0 {
                    let loc = self
                        .empty_turret_sample
                        .as_deref()
                        .map(|p| format!(" (e.g. {p})"))
                        .unwrap_or_default();
                    let low_tail = if self.low_ammo_unfed_turrets > 0 {
                        format!(" + {} unfed low-ammo turret(s)", self.low_ammo_unfed_turrets)
                    } else {
                        String::new()
                    };
                    parts.push(format!("{} empty turret(s){loc}{low_tail}", self.empty_turrets));
                }
                if self.off_network_damaged > 0 {
                    if let Some(ref smp) = self.off_network_damaged_sample {
                        parts.push(format!("{} off-network damaged ({smp}, bots cannot reach)", self.off_network_damaged));
                    } else {
                        parts.push(format!("{} off-network damaged (bots cannot reach)", self.off_network_damaged));
                    }
                }
                if let Some(ref bridge_cmd) = self.disconnected_power_bridge_cmd {
                    parts.push(format!("disconnected power grid -> {bridge_cmd}"));
                }
                let msg = format!(
                    "P0_SURVIVAL_STALLED ({}m unresolved): {} — fix fuel/power/ammo BEFORE side-quests!",
                    secs / 60,
                    parts.join(", ")
                );
                if required_action.is_none() {
                    required_action = Some(if let Some(ref bridge_cmd) = self.disconnected_power_bridge_cmd {
                        format!("Reconnect disconnected power grid in ONE call: {bridge_cmd}")
                    } else if self.no_fuel_boilers > 0 || self.boiler_fuel_deficit.is_some() {
                        if self.no_fuel_boiler_samples.is_empty() {
                            "Restore boiler coal supply / expand coal mining IMMEDIATELY: check power_networks() boiler_health.low_fuel_samples + diagnose_product(item='coal'), refuel boilers and expand coal drills before side-quests!".into()
                        } else {
                            format!(
                                "Restore boiler coal supply IMMEDIATELY at [{}]: inspect fuel belt/inserters feeding those dry boilers, refuel them via ai_transfer, and check diagnose_product(item='coal') BEFORE side-quests!",
                                self.no_fuel_boiler_samples.join(", ")
                            )
                        }
                    } else if self.empty_turrets > 0 {
                        let loc = self
                            .empty_turret_sample
                            .as_deref()
                            .map(|p| format!(" starting near {p}"))
                            .unwrap_or_default();
                        format!("Restock {} empty turret(s){loc} immediately via ai_fetch_items(items=['firearm-magazine']) + ai_maintenance_sweep(min_turret_ammo=10)!", self.empty_turrets)
                    } else if self.off_network_damaged > 0 {
                        let loc = self
                            .off_network_damaged_sample
                            .as_deref()
                            .unwrap_or("remote defense");
                        format!(
                            "Off-network damaged defense at {loc} is OUTSIDE roboport coverage (bots CANNOT repair it) — carry repair-pack and run ai_maintenance_sweep(repair_health_ratio=0.99) or ai_walk_to + ai_repair!"
                        )
                    } else {
                        "Expand power generation immediately to end brownout.".into()
                    });
                }
                blockers.push(msg);
            }
        }

        // Channel B: Research idle stagnation
        if let Some(since) = self.research_idle_since {
            let secs = now.saturating_duration_since(since).as_secs();
            let idle_polls = self.consecutive_research_idle_polls;
            let has_ready = !self.ready_pack_techs.is_empty();
            let lv = if has_ready {
                if secs >= 360 || idle_polls >= 9 {
                    PressureLevel::Critical
                } else if secs >= 180 || idle_polls >= 6 {
                    PressureLevel::Escalated
                } else if secs >= 60 || idle_polls >= 3 {
                    PressureLevel::Warning
                } else {
                    PressureLevel::None
                }
            } else if secs >= 1200 {
                PressureLevel::Critical
            } else if secs >= 600 || idle_polls >= 8 {
                PressureLevel::Escalated
            } else if secs >= 300 || idle_polls >= 4 {
                PressureLevel::Warning
            } else {
                PressureLevel::None
            };
            if lv != PressureLevel::None {
                level = level.max(lv);
                if has_ready {
                    let quoted: Vec<String> = self
                        .ready_pack_techs
                        .iter()
                        .take(3)
                        .map(|t| format!("'{t}'"))
                        .collect();
                    let cmd = format!(
                        "ai_research(op='start', technologies=[{}], require_available_packs=true)",
                        quoted.join(", ")
                    );
                    blockers.push(format!(
                        "RESEARCH_IDLE ({}m): {} CURRENT-PACK tech(s) can start RIGHT NOW with packs ALREADY in your factory (NOT waiting for military/purple!) -> {cmd}",
                        secs / 60,
                        self.ready_pack_techs.len()
                    ));
                    if required_action.is_none() {
                        required_action = Some(format!("Call {cmd} immediately to restart idle labs!"));
                    }
                } else if let Some(ref np) = self.next_science_pack {
                    blockers.push(format!(
                        "RESEARCH_IDLE ({}m): all current-pack techs finished — automate '{np}' to resume research!",
                        secs / 60
                    ));
                    if required_action.is_none() {
                        required_action = Some(format!(
                            "Automate next science pack '{np}' (or launch first Space Platform if rocket-silo is unlocked)."
                        ));
                    }
                } else {
                    blockers.push(format!(
                        "RESEARCH_IDLE ({}m): labs have no active research — call research_status() and queue a ready tech!",
                        secs / 60
                    ));
                    if required_action.is_none() {
                        required_action = Some("Call research_status() and queue research immediately.".into());
                    }
                }
            }
        } else if let Some(ref tech) = self.current_research
            && let Some(since) = self.research_progress_last_moved_at
        {
            // Channel B2: Active research frozen OR severely degraded (e.g. 10/12 labs missing packs while 1-2 trickle!)
            // Combine local elapsed timer with Factorio-persisted `stalled_seconds` so MCP restarts don't erase a freeze,
            // and track `labs_degraded_since` independently so a 0.5% trickle from 1 lab doesn't mask 10 dark labs!
            let secs = now
                .saturating_duration_since(since)
                .as_secs()
                .max(self.research_observed_stalled_secs);
            let degraded_secs = self
                .labs_degraded_since
                .map(|s| now.saturating_duration_since(s).as_secs())
                .unwrap_or(0);
            let eff_secs = if self.missing_science_labs >= 6 || self.lab_utilization_degraded {
                secs.max(degraded_secs)
            } else {
                secs
            };
            let all_labs_dark = self.active_labs == Some(0) && self.total_labs.unwrap_or(0) > 0;
            let starved_labs = self.lab_utilization_degraded || self.missing_science_labs >= 4 || !self.stalled_research_packs.is_empty();
            let lv = if all_labs_dark {
                if secs >= 300 {
                    PressureLevel::Critical
                } else if secs >= 150 {
                    PressureLevel::Escalated
                } else if secs >= 60 {
                    PressureLevel::Warning
                } else {
                    PressureLevel::None
                }
            } else if starved_labs {
                let severe_starved = self.missing_science_labs >= 8;
                if (severe_starved && eff_secs >= 300) || eff_secs >= 420 {
                    PressureLevel::Critical
                } else if (severe_starved && eff_secs >= 180) || eff_secs >= 240 {
                    PressureLevel::Escalated
                } else if (severe_starved && eff_secs >= 90) || eff_secs >= 120 {
                    PressureLevel::Warning
                } else {
                    PressureLevel::None
                }
            } else if secs >= 480 {
                PressureLevel::Escalated
            } else if secs >= 240 {
                PressureLevel::Warning
            } else {
                PressureLevel::None
            };
            if lv != PressureLevel::None {
                level = level.max(lv);
                let pct = (self.research_progress * 100.0).clamp(0.0, 100.0);
                let lab_desc = match (self.active_labs, self.total_labs) {
                    (Some(a), Some(t)) if t > 0 => format!(" ({a}/{t} labs active)"),
                    _ if self.missing_science_labs > 0 => {
                        format!(" ({} labs missing science packs)", self.missing_science_labs)
                    }
                    _ => String::new(),
                };
                if let Some(first_pack) = self.stalled_research_packs.first() {
                    let plist = self.stalled_research_packs.join(", ");
                    let cmd = format!(
                        "diagnose_product(item='{first_pack}') + trace_item_flow(item='{first_pack}')"
                    );
                    if !self.alternative_research_techs.is_empty() {
                        let qalts: Vec<String> = self
                            .alternative_research_techs
                            .iter()
                            .map(|t| format!("'{t}'"))
                            .collect();
                        let sw_cmd = format!(
                            "ai_research(op='start', technologies=[{}], require_available_packs=true)",
                            qalts.join(", ")
                        );
                        blockers.push(format!(
                            "RESEARCH_PROGRESS_STALLED ({}m stalled/degraded at {:.1}% on '{tech}'{lab_desc}): bottleneck pack(s) [{plist}] — switch immediately via {sw_cmd} OR scale '{first_pack}' via {cmd}!",
                            eff_secs / 60,
                            pct
                        ));
                        if required_action.is_none() {
                            required_action = Some(format!(
                                "Either switch immediately to a non-bottleneck tech ({sw_cmd}) OR unblock/scale '{first_pack}' via {cmd}!"
                            ));
                        }
                    } else {
                        blockers.push(format!(
                            "RESEARCH_PROGRESS_STALLED ({}m stalled/degraded at {:.1}% on '{tech}'{lab_desc}): bottleneck pack(s) [{plist}] (0 non-bottleneck alternatives available) — run {cmd} and expand '{first_pack}' production immediately!",
                            eff_secs / 60,
                            pct
                        ));
                        if required_action.is_none() {
                            required_action = Some(format!(
                                "Unblock/expand starved science pack '{first_pack}' via {cmd} so '{tech}' ({pct:.1}%) finishes!"
                            ));
                        }
                    }
                } else {
                    blockers.push(format!(
                        "RESEARCH_PROGRESS_STALLED ({}m stalled/degraded at {:.1}% on '{tech}'{lab_desc}): run research_status() + diagnose_product on missing science pack(s) to unblock labs!",
                        eff_secs / 60,
                        pct
                    ));
                    if required_action.is_none() {
                        required_action = Some(format!(
                            "Call research_status() to inspect pack_diagnosis.bottleneck_packs and restore science feed for '{tech}' ({pct:.1}%)."
                        ));
                    }
                }
            }
        }

        // Channel C: Post-rocket-silo launch milestone stagnation (tracked independently of side-tech research!)
        if self.silo_researched
            && self.rocket_next_milestone.as_deref() != Some("ROCKET_OPERATIONAL")
            && let Some(since) = self.rocket_stalled_since
        {
            let secs = now.saturating_duration_since(since).as_secs();
            let calls = self.calls_since_rocket_progress;
            let zero_silos = self.silo_count == 0;
            let ready_in_asm = self.silo_ready_in_assembler.is_some();
            let lv = if ready_in_asm
                || (zero_silos && (secs >= 480 || calls >= 60))
                || secs >= 900
                || calls >= 80
            {
                PressureLevel::Critical
            } else if (zero_silos && (secs >= 240 || calls >= 35)) || secs >= 480 || calls >= 45 {
                PressureLevel::Escalated
            } else if (zero_silos && (secs >= 60 || calls >= 15)) || secs >= 180 || calls >= 20 {
                PressureLevel::Warning
            } else {
                PressureLevel::None
            };
            if lv != PressureLevel::None {
                level = level.max(lv);
                let ms = self
                    .rocket_next_milestone
                    .as_deref()
                    .unwrap_or("BUILD_ROCKET_SILO");
                let detail = if self.silo_count == 0 {
                    let unbuilt_suffix = if self.rocket_unbuilt_chains.is_empty() {
                        String::new()
                    } else {
                        format!(
                            " [0-assembler unbuilt chains: {}]",
                            self.rocket_unbuilt_chains.join(", ")
                        )
                    };
                    if self.rocket_missing_summary.is_empty() {
                        format!(
                            "0 silos built (materials ready — craft rocket-silo in an assembling-machine-2 or backpack & stamp `builtin/rocket/rocket_silo_pad` NOW){unbuilt_suffix}"
                        )
                    } else {
                        format!(
                            "0 silos built; missing BOM: {}{unbuilt_suffix}",
                            self.rocket_missing_summary.join(", ")
                        )
                    }
                } else if !self.rocket_part_bottlenecks.is_empty() {
                    let unbuilt_suffix = if self.rocket_unbuilt_chains.is_empty() {
                        String::new()
                    } else {
                        format!(
                            " [0-assembler chains: {}]",
                            self.rocket_unbuilt_chains.join(", ")
                        )
                    };
                    format!(
                        "{} silo(s) built, parts={}, bottleneck(s): {}{unbuilt_suffix}",
                        self.silo_count,
                        self.rocket_parts_total,
                        self.rocket_part_bottlenecks.join(", ")
                    )
                } else {
                    format!(
                        "{} silo(s), parts={}, platforms={} — load payload via `ai_transfer` & launch via `ai_configure(launch_rocket=true / send_to_orbit_automatically=true / create_space_platform=...)`!",
                        self.silo_count, self.rocket_parts_total, self.space_platforms_count
                    )
                };
                blockers.push(format!(
                    "ROCKET_MILESTONE_STALLED ({}m / {} calls without macro progress, milestone={ms}): {detail} — STOP looping on mall upgrades or minor belt polish!",
                    secs / 60,
                    calls
                ));
                if required_action.is_none() {
                    required_action = Some(
                        self.rocket_executable_next_step.clone().unwrap_or_else(|| {
                            format!(
                                "Suspend non-P0 side-quests (mall/belt polish) and execute rocket milestone {ms}: {detail}."
                            )
                        }),
                    );
                }
            }
        }

        // Channel D2: Core raw-material foundation deficits & depleted mining drills
        if let Some(since) = self.foundation_deficit_since {
            let secs = now.saturating_duration_since(since).as_secs();
            let lv = if self.severe_foundation_deficit {
                if secs >= 540 {
                    PressureLevel::Critical
                } else if secs >= 300 {
                    PressureLevel::Escalated
                } else if secs >= 120 {
                    PressureLevel::Warning
                } else {
                    PressureLevel::None
                }
            } else if secs >= 600 {
                PressureLevel::Escalated
            } else if secs >= 240 {
                PressureLevel::Warning
            } else {
                PressureLevel::None
            };
            if lv != PressureLevel::None {
                level = level.max(lv);
                let mut fparts = self.foundation_deficits.clone();
                if self.depleted_drills >= 15 {
                    fparts.push(format!("{} depleted mining drills", self.depleted_drills));
                }
                blockers.push(format!(
                    "FOUNDATION_DEFICIT ({}m): {} — stabilize raw ore/smelting/coal supply & check belt overload (`scan_belt_lines(anomalies_only=true)` + `diagnose_product` producer_clusters/belt_limits) BEFORE expanding downstream lines!",
                    secs / 60,
                    fparts.join(", ")
                ));
                if required_action.is_none() {
                    let diag_cmd = self
                        .top_foundation_deficit_item
                        .as_deref()
                        .map(|it| format!("diagnose_product(item='{it}')"))
                        .unwrap_or_else(|| "diagnose_product(...)".into());
                    required_action = Some(format!(
                        "Stabilize severe foundation deficit now: run `{diag_cmd}` + `scan_belt_lines(anomalies_only=true)` and expand smelting/mining before new tech expansion."
                    ));
                }
            }
        }

        // Channel G: Hazard roboport suicide-bridges, bot fleet wipeout, and empty roboport networks
        if !self.hazard_roboports.is_empty() {
            level = PressureLevel::Critical;
            let hz_list = self.hazard_roboports.join(", ");
            blockers.push(format!(
                "HAZARD_ROBOPORT_BRIDGE: {} roboport(s) [{hz_list}] overlap enemy nests / active combat alerts — bots dispatched into this zone will be wiped out!",
                self.hazard_roboports.len()
            ));
            if required_action.is_none() {
                required_action = Some(format!(
                    "Disconnect/mine hazard roboport(s) [{hz_list}] or clear nearby enemy nests FIRST — do NOT insert new construction-robots until the suicide bridge is broken!"
                ));
            }
        } else if let Some(prev_bots) = self.bot_wipeout_from
            && self.empty_roboport_count > 0
        {
            level = PressureLevel::Critical;
            blockers.push(format!(
                "BOT_FLEET_WIPEOUT: construction-robots dropped from {prev_bots} -> 0 across {} roboport(s) — check logistic_networks() `hazard_roboports` and disconnect any roboport bridging into biter fire BEFORE restocking bots!",
                self.empty_roboport_count
            ));
            if required_action.is_none() {
                required_action = Some(
                    "Run logistic_networks() to inspect `hazard_roboports` & disconnect any roboport reaching enemy nests/combat zones, then restock construction-robots!"
                        .into(),
                );
            }
        }

        let eff_ghosts = self.empty_roboport_ghosts.max(self.last_known_ghosts);
        if let Some(since) = self.empty_roboport_since
            && self.empty_roboport_count > 0
            && eff_ghosts >= 10
        {
            let secs = now.saturating_duration_since(since).as_secs();
            let severe_empty_grid = self.empty_roboport_count >= 8 && eff_ghosts >= 10;
            let lv = if (severe_empty_grid && secs >= 120)
                || (secs >= 240 && eff_ghosts >= 50)
                || (secs >= 300 && eff_ghosts >= 30)
            {
                PressureLevel::Critical
            } else if (severe_empty_grid && secs >= 45)
                || (secs >= 120 && eff_ghosts >= 50)
                || (secs >= 240 && eff_ghosts >= 20)
            {
                PressureLevel::Escalated
            } else if severe_empty_grid || (secs >= 30 && eff_ghosts >= 50) || secs >= 90 {
                PressureLevel::Warning
            } else {
                PressureLevel::None
            };
            if lv != PressureLevel::None {
                level = level.max(lv);
                let u_hint = self
                    .empty_roboport_unit
                    .map(|u| format!(" (e.g. unit_number={u})"))
                    .unwrap_or_default();
                let idle_hint = self
                    .empty_roboport_idle_bots_hint
                    .as_deref()
                    .map(|h| format!(" [{h}]"))
                    .unwrap_or_default();
                blockers.push(format!(
                    "EMPTY_ROBOPORT_NETWORK ({}m): {} roboport(s) deployed with 0 construction-robots while {} ghost(s) sit unbuilt{idle_hint} — DO NOT claim robots will build/repair ghosts until bots are inserted into a roboport{u_hint}!",
                    secs / 60,
                    self.empty_roboport_count,
                    eff_ghosts
                ));
                if required_action.is_none() {
                    required_action = Some(format!(
                        "Call logistic_networks() / ai_fetch_items(items=['construction-robot']) or diagnose_product(item='construction-robot') and insert construction-robot(s) into roboport{u_hint} via ai_transfer NOW."
                    ));
                }
            }
        }

        // Channel E: Commute ping-pong waste & chained short-hop long marches (e.g. 8x 45-tile hops = 380 tiles)
        if self.consecutive_walk_calls >= 4 && self.consecutive_walk_tiles >= 120.0 {
            let lv = if self.consecutive_walk_calls >= 6 && self.consecutive_walk_tiles >= 200.0 {
                PressureLevel::Escalated
            } else {
                PressureLevel::Warning
            };
            level = level.max(lv);
            let bot_note = if self.empty_roboport_count > 0 {
                format!(
                    " You already have {} roboport(s) with 0 construction-robots — inserting bots eliminates long manual foot expeditions!",
                    self.empty_roboport_count
                )
            } else {
                String::new()
            };
            blockers.push(format!(
                "CHAINED_WALK_MARATHON ({} consecutive ai_walk_to calls covering {:.0} tiles with 0 build/work ops): STOP chaining ~40-tile walk hops! Pass the final destination or full corridor `waypoints` in ONE ai_walk_to call — and do NOT march hundreds of tiles toward enemy nests without turret cover.{bot_note}",
                self.consecutive_walk_calls, self.consecutive_walk_tiles
            ));
            if required_action.is_none() {
                required_action = Some(if self.empty_roboport_count > 0 {
                    "Stop chaining manual walks: insert construction-robot(s) into a roboport via ai_transfer so bots handle distant ghosts, or pass full `waypoints` in ONE ai_walk_to call.".into()
                } else {
                    "Stop splitting long walks into repeated ~40-tile hops — pass full corridor `waypoints` in ONE ai_walk_to call and batch all zone work per trip.".into()
                });
            }
        }
        let walk_trips = self.recent_walks.len() as u64;
        let walk_tiles: f64 = self.recent_walks.iter().map(|(_, d)| *d).sum();
        let total_ops: u64 = self.recent_ops.iter().map(|(_, n)| *n).sum();
        let ops_per_walk = if walk_trips > 0 {
            total_ops as f64 / walk_trips as f64
        } else {
            99.0
        };
        if walk_trips >= 5 && walk_tiles >= 120.0 && ops_per_walk < 2.2 {
            let lv = if walk_trips >= 9 && walk_tiles >= 240.0 && ops_per_walk < 1.5 {
                PressureLevel::Escalated
            } else {
                PressureLevel::Warning
            };
            level = level.max(lv);
            blockers.push(format!(
                "COMMUTE_PING_PONG_WASTE (last 6m: walked {:.0} tiles across {} trips, only {:.1} ops/trip): STOP walking across the base for 1-2 actions! If logistic-robotics is unlocked, configure `ai_personal_logistics(action='set', ...)` so logistic robots auto-restock staples & auto-trash ore/wood; otherwise fetch the ENTIRE zone BOM in ONE ai_fetch_items(round_to_stacks=true) trip, batch ALL nearby builds/repairs/wiring in ONE code_mode script, and use ai_walk_to(wait=false) + ai_craft(wait=false).",
                walk_tiles, walk_trips, ops_per_walk
            ));
            if required_action.is_none() {
                required_action = Some(
                    "Set up ai_personal_logistics (once logistic-robotics is unlocked) or fetch full zone BOM + building staples in ONE ai_fetch_items(round_to_stacks=true) call and execute the whole zone in ONE batched code_mode script."
                        .into(),
                );
            }
        }

        if self.consecutive_ai_status_polls >= 5 {
            let lv = if self.consecutive_ai_status_polls >= 10 {
                PressureLevel::Escalated
            } else {
                PressureLevel::Warning
            };
            level = level.max(lv);
            blockers.push(format!(
                "AI_STATUS_POLL_LOOP ({} consecutive ai_status polls with 0 physical actions): STOP busy-polling ai_status while walking/crafting — use ai_walk_to(wait=true) or ai_wait(until=['walk','craft'], timeout_secs=30) instead!",
                self.consecutive_ai_status_polls
            ));
            if required_action.is_none() {
                required_action = Some(
                    "Replace repeated ai_status polling with ai_walk_to(wait=true) or ai_wait(until=['walk','craft'], timeout_secs=30), then batch your work in code_mode."
                        .into(),
                );
            }
        }

        // Channel D3: Read-only / zero-op spin-loop & passive waiting detector (20+ read-only calls,
        // >=3m elapsed with >=12 read-only calls & 0 physical work, repeated 0/N empty inspect_entity probes,
        // or repeated 0-op ai_build_blueprint re-verifications with ZERO physical work)
        let no_work_secs = now
            .saturating_duration_since(self.last_physical_work_at)
            .as_secs();
        if self.calls_since_physical_work >= 20
            || (no_work_secs >= 180 && self.calls_since_physical_work >= 12)
            || self.consecutive_empty_inspects >= 3
            || self.consecutive_noop_blueprints >= 3
        {
            let lv = if self.calls_since_physical_work >= 45
                || (no_work_secs >= 300 && self.calls_since_physical_work >= 20)
            {
                PressureLevel::Critical
            } else if self.calls_since_physical_work >= 25
                || (no_work_secs >= 180 && self.calls_since_physical_work >= 12)
                || self.consecutive_empty_inspects >= 5
                || self.consecutive_noop_blueprints >= 5
            {
                PressureLevel::Escalated
            } else {
                PressureLevel::Warning
            };
            level = level.max(lv);
            let extra = if self.consecutive_empty_inspects >= 3 {
                format!(" (including {} consecutive empty 0/N inspect_entity or mostly-missing probes — refresh coords ONCE via find_entities!)", self.consecutive_empty_inspects)
            } else if self.consecutive_noop_blueprints >= 3 {
                format!(" (including {} consecutive 0-op ai_build_blueprint re-verifications)", self.consecutive_noop_blueprints)
            } else if no_work_secs >= 180 {
                format!(" ({}m elapsed standing idle without building/fixing)", no_work_secs / 60)
            } else {
                String::new()
            };
            blockers.push(format!(
                "READ_ONLY_SPIN_LOOP ({} consecutive calls with 0 physical build/wire/transfer/craft/research ops{extra}): STOP re-querying find_entities/inspect_entity/research_status or stamping 0-op blueprints — execute a concrete physical action NOW!",
                self.calls_since_physical_work
            ));
            if required_action.is_none() {
                required_action = Some(if self.empty_roboport_count > 0 {
                    format!(
                        "Stop spinning on read-only probes: insert construction-robot(s) into one of your {} empty roboport(s) via ai_transfer (or build/fix the top P0 issue) on your VERY NEXT turn!",
                        self.empty_roboport_count
                    )
                } else if self.silo_researched && self.silo_count == 0 {
                    self.rocket_executable_next_step.clone().unwrap_or_else(|| {
                        "Stop spinning on read-only probes: craft/place your rocket-silo (or fix boiler coal/power) on your VERY NEXT turn!".into()
                    })
                } else {
                    "Stop spinning on read-only probes: execute a concrete physical action (`ai_place`, `ai_transfer`, `ai_wire`, `ai_mine`, or `code_mode`) on your VERY NEXT turn!".into()
                });
            }
        }

        // Channel D: General macro-velocity stagnation (long call streak with zero research/rocket advance)
        let macro_stall_secs = now
            .saturating_duration_since(self.last_macro_progress_at)
            .as_secs();
        if level == PressureLevel::None
            && macro_stall_secs >= 900
            && self.calls_since_macro_progress >= 50
            && now.saturating_duration_since(self.started_at) >= Duration::from_secs(900)
        {
            level = if macro_stall_secs >= 1500 && self.calls_since_macro_progress >= 90 {
                PressureLevel::Escalated
            } else {
                PressureLevel::Warning
            };
            blockers.push(format!(
                "LOW_MACRO_VELOCITY ({}m / {} calls with 0 tech or rocket milestone advances) — stop micro-tweaking and finish the next strategic milestone!",
                macro_stall_secs / 60,
                self.calls_since_macro_progress
            ));
            required_action = Some(
                "Run factory_snapshot() + research_status() and push the next tech tier or rocket launch instead of minor side-quests."
                    .into(),
            );
        }

        if level == PressureLevel::None || blockers.is_empty() {
            return None;
        }

        // Cadence gate: anti-spam at Warning, frequent at Escalated, EVERY call at Critical!
        let since_emit_secs = self
            .last_emit_at
            .map(|t| now.saturating_duration_since(t).as_secs())
            .unwrap_or(u64::MAX);
        let should_emit = match level {
            PressureLevel::None => false,
            PressureLevel::Warning => self.calls_since_last_emit >= 4 || since_emit_secs >= 45,
            PressureLevel::Escalated => self.calls_since_last_emit >= 2 || since_emit_secs >= 20,
            PressureLevel::Critical => true,
        };
        if !should_emit {
            return None;
        }

        self.calls_since_last_emit = 0;
        self.last_emit_at = Some(now);

        Some(json!({
            "level": level.as_str(),
            "stagnation_secs": macro_stall_secs,
            "calls_since_macro_progress": self.calls_since_macro_progress,
            "blockers": blockers,
            "required_action": required_action.unwrap_or_else(|| "Execute the highest-priority blocker above immediately.".into()),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escalates_on_idle_labs_with_ready_current_pack_techs_and_clears_on_start() {
        let t0 = Instant::now();
        let mut wd = ProgressWatchdog::new_at(t0);
        let rs = json!({
            "researched_count": 95,
            "current_research": null,
            "research_progress": 0.0,
            "researchable_with_current_packs": [
                {"name": "battery-mk2-equipment"},
                {"name": "personal-roboport-equipment"}
            ]
        });
        wd.observe("research_status", &rs, t0);
        assert!(wd.maybe_pressure("ai_status", t0 + Duration::from_secs(10)).is_none());

        // 70s idle with ready current-pack techs -> WARNING with exact ai_research command
        let p1 = wd
            .maybe_pressure("ai_walk_to", t0 + Duration::from_secs(70))
            .expect("expected WARNING pressure");
        assert_eq!(p1["level"], "WARNING");
        assert!(p1["required_action"]
            .as_str()
            .unwrap()
            .contains("battery-mk2-equipment"));

        // 400s idle -> CRITICAL on every call
        let p3 = wd
            .maybe_pressure("ai_place", t0 + Duration::from_secs(400))
            .expect("expected CRITICAL pressure");
        assert_eq!(p3["level"], "CRITICAL");
        let p3_next = wd
            .maybe_pressure("ai_place", t0 + Duration::from_secs(401))
            .expect("CRITICAL must fire on every call");
        assert_eq!(p3_next["level"], "CRITICAL");

        // Starting research immediately clears research-idle pressure
        wd.observe(
            "ai_research",
            &json!({"ok": true, "current_research": "battery-mk2-equipment"}),
            t0 + Duration::from_secs(405),
        );
        assert!(wd.maybe_pressure("ai_place", t0 + Duration::from_secs(406)).is_none());
    }

    #[test]
    fn escalates_when_rocket_silo_unlocked_but_zero_silos_across_many_calls() {
        let t0 = Instant::now();
        let mut wd = ProgressWatchdog::new_at(t0);
        let snap = json!({
            "research": {"researched_count": 95, "current_research": "mining-productivity-2", "research_progress": 0.1},
            "rocket_progression": {
                "silo_researched": true,
                "silo_count": 0,
                "space_platforms_count": 0,
                "next_milestone": "COLLECT_ROCKET_SILO_BOM",
                "silo_missing_summary": ["steel-plate -500", "concrete -1000"]
            }
        });
        wd.observe("factory_snapshot", &snap, t0);

        // Simulate 82 side-quest calls PLUS side-tech progress ticks — rocket stall must NOT be masked!
        for i in 0..82 {
            wd.observe("ai_place", &json!({"ok": true}), t0 + Duration::from_secs(30));
            if i == 40 {
                wd.observe(
                    "research_status",
                    &json!({"researched_count": 96, "current_research": "weapon-shooting-speed-3", "research_progress": 0.25}),
                    t0 + Duration::from_secs(35),
                );
            }
        }
        let crit = wd
            .maybe_pressure("ai_place", t0 + Duration::from_secs(60))
            .expect("expected CRITICAL rocket stagnation pressure");
        assert_eq!(crit["level"], "CRITICAL");
        assert!(crit["blockers"][0]
            .as_str()
            .unwrap()
            .contains("ROCKET_MILESTONE_STALLED"));

        // Building a rocket silo resets macro progress & clears CRITICAL stall
        let snap_built = json!({
            "rocket_progression": {
                "silo_researched": true,
                "silo_count": 1,
                "space_platforms_count": 0,
                "next_milestone": "SCALE_ROCKET_PARTS"
            }
        });
        wd.observe("factory_snapshot", &snap_built, t0 + Duration::from_secs(65));
        assert!(wd
            .maybe_pressure("ai_place", t0 + Duration::from_secs(70))
            .is_none());
    }

    #[test]
    fn flags_commute_ping_pong_waste_and_foundation_deficits() {
        let t0 = Instant::now();
        let mut wd = ProgressWatchdog::new_at(t0);
        // 6 long walks with only 1 op total -> COMMUTE_PING_PONG_WASTE
        for i in 0..6 {
            wd.observe(
                "ai_walk_to",
                &json!({"arrived": true, "walk_distance_tiles": 35.0}),
                t0 + Duration::from_secs(10 * i),
            );
        }
        wd.observe("ai_place", &json!({"placed_count": 1}), t0 + Duration::from_secs(65));
        let p = wd
            .maybe_pressure("ai_walk_to", t0 + Duration::from_secs(70))
            .expect("expected commute waste pressure");
        assert!(p["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b.as_str().unwrap().contains("COMMUTE_PING_PONG_WASTE")));

        // Sustained core deficit + depleted drills -> FOUNDATION_DEFICIT
        wd.observe(
            "production_stats",
            &json!({"items": [{"name": "iron-plate", "produced_per_min": 500.0, "consumed_per_min": 640.0, "net_per_min": -140.0}]}),
            t0,
        );
        wd.observe(
            "factory_snapshot",
            &json!({"factory": {"issues_by_status": {"no_minable_resources": 31}}}),
            t0,
        );
        let p2 = wd
            .maybe_pressure("ai_status", t0 + Duration::from_secs(300))
            .expect("expected foundation deficit pressure");
        assert!(p2["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b.as_str().unwrap().contains("FOUNDATION_DEFICIT")));
    }

    #[test]
    fn escalates_when_active_research_is_frozen_due_to_missing_science_packs() {
        let t0 = Instant::now();
        let mut wd = ProgressWatchdog::new_at(t0);
        let rs = json!({
            "researched_count": 96,
            "current_research": "worker-robots-speed-3",
            "research_progress": 0.98,
            "stalled_seconds": 2580.0,
            "pack_diagnosis": {
                "lab_count": 14,
                "active_labs": 0,
                "missing_pack_labs": 14,
                "lab_utilization_degraded": true,
                "bottleneck_packs": [{"name": "chemical-science-pack", "labs_missing": 14, "total_labs": 14, "in_labs": 0, "prod_1m": 0.0}]
            }
        });
        wd.observe("research_status", &rs, t0);
        // Even 1s after MCP restart, Factorio-persisted stalled_seconds=2580s triggers IMMEDIATE CRITICAL naming chemical-science-pack!
        let p_imm = wd
            .maybe_pressure("ai_status", t0 + Duration::from_secs(1))
            .expect("expected immediate CRITICAL from persisted stalled_seconds");
        assert_eq!(p_imm["level"], "CRITICAL");
        assert!(p_imm["blockers"][0]
            .as_str()
            .unwrap()
            .contains("RESEARCH_PROGRESS_STALLED"));
        assert!(p_imm["required_action"]
            .as_str()
            .unwrap()
            .contains("chemical-science-pack"));

        // Progress advances + labs recover -> clears pressure
        let rs_ok = json!({
            "researched_count": 96,
            "current_research": "worker-robots-speed-3",
            "research_progress": 0.995,
            "stalled_seconds": 0.0,
            "pack_diagnosis": {
                "lab_count": 14,
                "active_labs": 12,
                "missing_pack_labs": 0,
                "lab_utilization_degraded": false,
                "bottleneck_packs": []
            }
        });
        wd.observe("research_status", &rs_ok, t0 + Duration::from_secs(5));
        assert!(wd
            .maybe_pressure("ai_place", t0 + Duration::from_secs(10))
            .is_none());
    }

    #[test]
    fn escalates_empty_roboport_network_with_pending_ghosts() {
        let t0 = Instant::now();
        let mut wd = ProgressWatchdog::new_at(t0);
        wd.observe(
            "factory_health_check",
            &json!({
                "machines": {"no_fuel_boilers": 0, "by_issue": []},
                "empty_turrets": {"total": 0},
                "empty_roboport_network": {
                    "roboports": 6,
                    "construction_bots": 0,
                    "logistic_bots": 0,
                    "pending_ghosts": 106,
                    "sample_roboport": {"unit_number": 9001}
                }
            }),
            t0,
        );
        let p1 = wd
            .maybe_pressure("ai_status", t0 + Duration::from_secs(45))
            .expect("expected empty roboport warning");
        assert_eq!(p1["level"], "WARNING");
        assert!(p1["blockers"][0]
            .as_str()
            .unwrap()
            .contains("EMPTY_ROBOPORT_NETWORK"));
        let p2 = wd
            .maybe_pressure("ai_status", t0 + Duration::from_secs(125))
            .expect("expected empty roboport escalated");
        assert_eq!(p2["level"], "ESCALATED");

        // Inserting construction robots clears the alert
        wd.observe(
            "logistic_networks",
            &json!({
                "networks": [{"cells_count": 6, "all_construction_robots": 25}]
            }),
            t0 + Duration::from_secs(130),
        );
        assert!(wd
            .maybe_pressure("ai_place", t0 + Duration::from_secs(135))
            .is_none());
    }

    #[test]
    fn immediate_critical_pressure_when_engineer_under_attack() {
        let t0 = Instant::now();
        let mut wd = ProgressWatchdog::new_at(t0);
        wd.observe(
            "ai_status",
            &json!({
                "active": true,
                "health": 180.0,
                "max_health": 250.0,
                "under_attack": true,
                "combat_alert": {
                    "seconds_ago": 0.5,
                    "last_damage": 24.0,
                    "evading": true,
                    "retreat_position": {"x": -160.0, "y": -140.0}
                }
            }),
            t0,
        );
        // Must fire CRITICAL immediately on the very next read-only call (e.g. audit_belt_network)!
        let p = wd
            .maybe_pressure("audit_belt_network", t0 + Duration::from_secs(1))
            .expect("expected immediate combat survival pressure");
        assert_eq!(p["level"], "CRITICAL");
        assert!(p["blockers"][0]
            .as_str()
            .unwrap()
            .contains("AI_ENGINEER_UNDER_ATTACK"));
        assert!(p["required_action"]
            .as_str()
            .unwrap()
            .contains("-160.0"));

        // Full health clears alert
        wd.observe(
            "ai_status",
            &json!({"active": true, "health": 250.0, "max_health": 250.0, "under_attack": false}),
            t0 + Duration::from_secs(10),
        );
        assert!(wd
            .maybe_pressure("ai_place", t0 + Duration::from_secs(11))
            .is_none());
    }

    #[test]
    fn catches_order_independent_empty_roboports_iron_ore_deficit_and_chained_walk_marathon() {
        let t0 = Instant::now();
        let mut wd = ProgressWatchdog::new_at(t0);
        // Order: factory_snapshot (99 ghosts + iron-ore -85/m) BEFORE logistic_networks (9 roboports, 0 bots)
        wd.observe(
            "factory_snapshot",
            &json!({
                "factory": {"ghosts": 99, "issues_by_status": {}},
                "economy": {
                    "top_items_1m": [
                        {"name": "iron-ore", "prod_1m": 845.0, "cons_1m": 931.0}
                    ]
                }
            }),
            t0,
        );
        wd.observe(
            "logistic_networks",
            &json!({
                "total_roboports": 9,
                "total_construction_robots": 0,
                "networks": [{"roboports": 9, "robots": {"total": 0, "construction_total": 0}}],
                "empty_roboport_warning": {
                    "pending_ghosts": 99,
                    "sample_roboport": {"unit_number": 777},
                    "idle_construction_robots_found": {"in_backpack": 0, "in_chests": 18}
                }
            }),
            t0 + Duration::from_secs(5),
        );
        // 50s later with 99 ghosts -> WARNING already fires with unit_number & chest count!
        let p_rp = wd
            .maybe_pressure("ai_status", t0 + Duration::from_secs(55))
            .expect("expected empty roboport warning regardless of tool call order");
        let b0 = p_rp["blockers"][0].as_str().unwrap();
        assert!(b0.contains("EMPTY_ROBOPORT_NETWORK") && b0.contains("777") && b0.contains("18 idle"));

        // 5 chained ~45-tile ai_walk_to hops -> CHAINED_WALK_MARATHON
        for i in 0..5 {
            wd.observe(
                "ai_walk_to",
                &json!({"arrived": true, "distance": 45.0}),
                t0 + Duration::from_secs(60 + i * 5),
            );
        }
        let p_walk = wd
            .maybe_pressure("ai_status", t0 + Duration::from_secs(90))
            .expect("expected chained walk marathon warning");
        assert!(p_walk["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b.as_str().unwrap().contains("CHAINED_WALK_MARATHON")));

        // 250s after iron-ore -86/m snapshot -> FOUNDATION_DEFICIT catches iron-ore too!
        let p_ore = wd
            .maybe_pressure("ai_status", t0 + Duration::from_secs(260))
            .expect("expected iron-ore foundation deficit");
        assert!(p_ore["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b.as_str().unwrap().contains("iron-ore -86/m")));
    }

    #[test]
    fn fast_escalates_severe_boiler_fuel_crisis_and_coal_deficit() {
        let t0 = Instant::now();
        let mut wd = ProgressWatchdog::new_at(t0);
        wd.observe(
            "power_networks",
            &json!({
                "no_fuel_boiler_count": 4,
                "primary_network_satisfaction": 1.0,
                "fuel_supply_deficits": [{"item": "coal", "prod_1m": 335.0, "cons_1m": 346.0}]
            }),
            t0,
        );
        wd.observe(
            "production_stats",
            &json!({
                "items": [
                    {"name": "coal", "produced_per_min": 335.0, "consumed_per_min": 346.0, "net_per_min": -11.0}
                ]
            }),
            t0,
        );
        // 35s with 4 dry boilers + coal deficit -> WARNING immediately (not waiting 90s!)
        let p1 = wd
            .maybe_pressure("ai_status", t0 + Duration::from_secs(35))
            .expect("expected fast boiler fuel WARNING");
        assert_eq!(p1["level"], "WARNING");
        assert!(p1["blockers"][0].as_str().unwrap().contains("4 boiler(s) out of fuel"));
        assert!(p1["required_action"].as_str().unwrap().contains("diagnose_product(item='coal')"));

        // 245s -> CRITICAL + coal -11/m caught in FOUNDATION_DEFICIT
        let p2 = wd
            .maybe_pressure("ai_status", t0 + Duration::from_secs(245))
            .expect("expected fast boiler fuel CRITICAL");
        assert_eq!(p2["level"], "CRITICAL");
        assert!(p2["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b.as_str().unwrap().contains("coal -11/m")));
    }

    #[test]
    fn catches_degraded_labs_despite_trickle_and_immediate_severe_empty_roboport_grid() {
        let t0 = Instant::now();
        let mut wd = ProgressWatchdog::new_at(t0);
        // 10/12 labs dark while 2 labs trickle progress +0.008 -> degraded timer must NOT reset!
        wd.observe(
            "research_status",
            &json!({
                "researched_count": 97,
                "current_research": "worker-robots-speed-4",
                "research_progress": 0.71,
                "pack_diagnosis": {
                    "active_labs": 2,
                    "lab_count": 12,
                    "missing_pack_labs": 10,
                    "lab_utilization_degraded": true,
                    "bottleneck_packs": [{"name": "utility-science-pack"}]
                }
            }),
            t0,
        );
        wd.observe(
            "research_status",
            &json!({
                "researched_count": 97,
                "current_research": "worker-robots-speed-4",
                "research_progress": 0.718,
                "pack_diagnosis": {
                    "active_labs": 2,
                    "lab_count": 12,
                    "missing_pack_labs": 10,
                    "lab_utilization_degraded": true,
                    "bottleneck_packs": [{"name": "utility-science-pack"}]
                }
            }),
            t0 + Duration::from_secs(130),
        );
        let p_deg = wd
            .maybe_pressure("ai_status", t0 + Duration::from_secs(135))
            .expect("expected degraded-lab warning despite slow trickle");
        assert!(p_deg["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b.as_str().unwrap().contains("utility-science-pack")));

        // 14 roboports + 0 bots + 151 ghosts -> immediate WARNING even at t+0s (post-restart!)
        let mut wd2 = ProgressWatchdog::new_at(t0);
        wd2.observe(
            "logistic_networks",
            &json!({
                "total_roboports": 14,
                "total_construction_robots": 0,
                "pending_ghosts": 151,
                "empty_roboport_warning": {
                    "pending_ghosts": 151,
                    "sample_roboport": {"unit_number": 909}
                }
            }),
            t0,
        );
        let p_imm = wd2
            .maybe_pressure("ai_status", t0 + Duration::from_secs(1))
            .expect("expected immediate WARNING for 14 empty roboports + 151 ghosts");
        assert_eq!(p_imm["level"], "WARNING");
        assert!(p_imm["blockers"][0].as_str().unwrap().contains("151 ghost(s)"));
        let p_crit = wd2
            .maybe_pressure("ai_status", t0 + Duration::from_secs(125))
            .expect("expected fast CRITICAL at 120s for severe empty roboport grid");
        assert_eq!(p_crit["level"], "CRITICAL");
    }

    #[test]
    fn detects_read_only_and_zero_op_blueprint_spin_loop() {
        let t0 = Instant::now();
        let mut wd = ProgressWatchdog::new_at(t0);
        // 42 consecutive read-only + 0-op ai_build_blueprint calls with ZERO physical work -> ESCALATED!
        for i in 0..30 {
            wd.observe("find_entities", &json!({"entities": []}), t0 + Duration::from_secs(i));
        }
        for i in 30..42 {
            wd.observe(
                "ai_build_blueprint",
                &json!({"ok": true, "placed_count": 0, "ghosts_placed": 0, "already_built": 5}),
                t0 + Duration::from_secs(i),
            );
        }
        let p = wd
            .maybe_pressure("inspect_entity", t0 + Duration::from_secs(45))
            .expect("expected READ_ONLY_SPIN_LOOP escalation");
        assert_eq!(p["level"], "ESCALATED");
        assert!(p["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b.as_str().unwrap().contains("READ_ONLY_SPIN_LOOP")));

        // Real blueprint wiring resets calls_since_physical_work!
        wd.observe(
            "ai_build_blueprint",
            &json!({"ok": true, "placed_count": 0, "ghosts_placed": 0, "wires_connected": 2}),
            t0 + Duration::from_secs(46),
        );
        assert!(wd.maybe_pressure("inspect_entity", t0 + Duration::from_secs(47)).is_none());
    }

    #[test]
    fn embeds_dry_boiler_coords_and_flags_empty_inspect_bursts() {
        let t0 = Instant::now();
        let mut wd = ProgressWatchdog::new_at(t0);
        wd.observe(
            "power_networks",
            &json!({
                "no_fuel_boiler_count": 3,
                "primary_network_satisfaction": 1.0,
                "stalled_boilers": [
                    {"unit_number": 4101, "position": {"x": -42.5, "y": 18.0}, "status": "no_fuel"},
                    {"unit_number": 4102, "position": {"x": -42.5, "y": 21.0}, "status": "no_fuel"}
                ]
            }),
            t0,
        );
        let p = wd
            .maybe_pressure("ai_status", t0 + Duration::from_secs(95))
            .expect("expected ESCALATED boiler pressure with exact coordinates");
        assert_eq!(p["level"], "ESCALATED");
        let b0 = p["blockers"][0].as_str().unwrap();
        assert!(b0.contains("(-42.5,18.0)#4101"), "missing boiler coords: {b0}");
        assert!(p["required_action"].as_str().unwrap().contains("(-42.5,18.0)#4101"));

        // 3 consecutive empty 0/N inspect_entity probes -> immediate READ_ONLY_SPIN_LOOP WARNING!
        let mut wd2 = ProgressWatchdog::new_at(t0);
        for i in 0..4 {
            wd2.observe(
                "inspect_entity",
                &json!({"count": 2, "found_count": 0, "missing_count": 2, "results": []}),
                t0 + Duration::from_secs(i),
            );
        }
        let p2 = wd2
            .maybe_pressure("inspect_entity", t0 + Duration::from_secs(5))
            .expect("expected WARNING on repeated empty inspect_entity probes");
        assert_eq!(p2["level"], "WARNING");
        assert!(p2["blockers"][0].as_str().unwrap().contains("empty 0/N inspect_entity"));
    }

    #[test]
    fn escalates_off_network_damaged_and_severe_iron_deficit() {
        let t0 = Instant::now();
        let mut wd = ProgressWatchdog::new_at(t0);
        wd.observe(
            "factory_health_check",
            &json!({
                "machines": {"no_fuel_boilers": 0, "by_issue": []},
                "empty_turrets": {"total": 0},
                "damaged": {
                    "total": 3,
                    "off_network_total": 3,
                    "samples": [
                        {"name": "gun-turret", "position": {"x": -120.5, "y": 44.5}, "outside_roboport_coverage": true}
                    ]
                }
            }),
            t0,
        );
        let p = wd
            .maybe_pressure("ai_status", t0 + Duration::from_secs(95))
            .expect("expected P0 survival warning for off-network damaged turrets");
        assert!(p["required_action"].as_str().unwrap().contains("OUTSIDE roboport coverage"));

        // Severe iron-plate -100/m deficit escalates quickly at 120s WARNING / 300s ESCALATED
        let mut wd2 = ProgressWatchdog::new_at(t0);
        wd2.observe(
            "production_stats",
            &json!({
                "items": [
                    {"name": "iron-plate", "produced_per_min": 611.0, "consumed_per_min": 711.0, "net_per_min": -100.0}
                ]
            }),
            t0,
        );
        let p2 = wd2
            .maybe_pressure("ai_status", t0 + Duration::from_secs(125))
            .expect("expected fast WARNING at 120s for severe -100/m iron-plate deficit");
        assert_eq!(p2["level"], "WARNING");
        assert!(p2["required_action"].as_str().unwrap().contains("diagnose_product(item='iron-plate')"));

        // Active red combat alert (`alerts` tool with entity_under_attack >= 2) preempts immediately!
        let mut wd3 = ProgressWatchdog::new_at(t0);
        wd3.observe(
            "alerts",
            &json!({
                "total": 4,
                "by_type": {"entity_under_attack": 2, "no_material_for_construction": 2},
                "alerts": [
                    {"type": "entity_under_attack", "entity": "gun-turret", "position": {"x": 88.0, "y": -44.0}}
                ]
            }),
            t0,
        );
        let p3 = wd3
            .maybe_pressure("find_entities", t0 + Duration::from_secs(5))
            .expect("expected immediate CRITICAL preemption on base red alert");
        assert_eq!(p3["level"], "CRITICAL");
        assert!(p3["blockers"][0].as_str().unwrap().contains("BASE_UNDER_ATTACK"));
        assert!(p3["blockers"][0].as_str().unwrap().contains("gun-turret@(88,-44)"));
    }

    #[test]
    fn escalates_time_based_standing_idle_and_degraded_research_alternatives() {
        let t0 = Instant::now();
        // 1) Time-based standing idle: 12 read-only calls across >180s -> ESCALATED; 20 calls across >360s -> CRITICAL
        let mut wd = ProgressWatchdog::new_at(t0);
        for i in 0..12 {
            wd.observe("find_entities", &json!({"entities": []}), t0 + Duration::from_secs(i * 16));
        }
        let p_esc = wd
            .maybe_pressure("find_entities", t0 + Duration::from_secs(195))
            .expect("expected ESCALATED pressure for >3m standing idle");
        assert_eq!(p_esc["level"], "ESCALATED");
        assert!(p_esc["blockers"][0].as_str().unwrap().contains("READ_ONLY_SPIN_LOOP"));

        for i in 12..20 {
            wd.observe("find_entities", &json!({"entities": []}), t0 + Duration::from_secs(200 + i * 10));
        }
        let p_crit = wd
            .maybe_pressure("find_entities", t0 + Duration::from_secs(370))
            .expect("expected CRITICAL pressure for >6m standing idle");
        assert_eq!(p_crit["level"], "CRITICAL");

        // 2) Degraded research with alternative_techs_without_bottleneck injects immediate switch command!
        let mut wd2 = ProgressWatchdog::new_at(t0);
        wd2.observe(
            "research_status",
            &json!({
                "researched_count": 99,
                "current_research": "physical-projectile-damage-4",
                "research_progress": 0.649,
                "stalled_seconds": 200.0,
                "pack_diagnosis": {
                    "lab_count": 12,
                    "active_labs": 2,
                    "missing_pack_labs": 10,
                    "lab_utilization_degraded": true,
                    "bottleneck_packs": [{"name": "military-science-pack", "labs_missing": 10}],
                    "alternative_techs_without_bottleneck": [
                        {"name": "electric-energy-distribution-2"}
                    ]
                }
            }),
            t0,
        );
        let p_alt = wd2
            .maybe_pressure("ai_status", t0 + Duration::from_secs(5))
            .expect("expected research stall pressure with non-bottleneck alternative");
        assert!(
            p_alt["required_action"]
                .as_str()
                .unwrap()
                .contains("electric-energy-distribution-2"),
            "missing non-bottleneck tech switch suggestion: {p_alt}"
        );
    }

    #[test]
    fn detects_hazard_roboport_bridge_bot_wipeout_and_audit_pollution_attacks() {
        let t0 = Instant::now();
        // 1) Hazard roboport bridge fires immediate CRITICAL before restocking bots
        let mut wd = ProgressWatchdog::new_at(t0);
        wd.observe(
            "logistic_networks",
            &json!({
                "total_roboports": 33,
                "total_construction_robots": 45,
                "pending_ghosts": 34
            }),
            t0,
        );
        wd.observe(
            "logistic_networks",
            &json!({
                "total_roboports": 33,
                "total_construction_robots": 0,
                "pending_ghosts": 34,
                "hazard_roboports": [
                    {"unit_number": 9001, "position": {"x": -120.0, "y": 40.0}, "nearby_spawners": 2, "attack_alerts": 4}
                ]
            }),
            t0 + Duration::from_secs(10),
        );
        let p = wd
            .maybe_pressure("ai_status", t0 + Duration::from_secs(12))
            .expect("expected immediate CRITICAL for hazard roboport bridge");
        assert_eq!(p["level"], "CRITICAL");
        assert!(p["blockers"][0].as_str().unwrap().contains("HAZARD_ROBOPORT_BRIDGE"));
        assert!(p["required_action"].as_str().unwrap().contains("(-120,40)#9001"));

        // 2) Bot fleet wipeout without explicit hazard_roboports still fires immediate CRITICAL
        let mut wd2 = ProgressWatchdog::new_at(t0);
        wd2.observe(
            "logistic_networks",
            &json!({ "total_roboports": 33, "total_construction_robots": 45, "pending_ghosts": 20 }),
            t0,
        );
        wd2.observe(
            "logistic_networks",
            &json!({ "total_roboports": 33, "total_construction_robots": 0, "pending_ghosts": 34 }),
            t0 + Duration::from_secs(5),
        );
        let p2 = wd2
            .maybe_pressure("find_entities", t0 + Duration::from_secs(6))
            .expect("expected immediate CRITICAL for 45->0 bot wipeout");
        assert_eq!(p2["level"], "CRITICAL");
        assert!(p2["blockers"][0].as_str().unwrap().contains("BOT_FLEET_WIPEOUT"));

        // 3) audit_pollution reporting active destroyed/attack alerts triggers Channel H2 BASE_UNDER_ATTACK
        let mut wd3 = ProgressWatchdog::new_at(t0);
        wd3.observe(
            "audit_pollution",
            &json!({
                "spawners_in_cloud_count": 0,
                "active_attack_alerts_count": 19,
                "active_destroyed_alerts_count": 12,
                "active_attack_zones": [
                    {"kind": "entity_destroyed", "position": {"x": -95.0, "y": 22.0}, "count": 12}
                ]
            }),
            t0,
        );
        let p3 = wd3
            .maybe_pressure("ai_status", t0 + Duration::from_secs(3))
            .expect("expected immediate CRITICAL BASE_UNDER_ATTACK from audit_pollution");
        assert_eq!(p3["level"], "CRITICAL");
        assert!(p3["blockers"][0].as_str().unwrap().contains("BASE_UNDER_ATTACK"));
        assert!(p3["blockers"][0].as_str().unwrap().contains("(-95,22)"));
    }

    #[test]
    fn total_core_plate_collapse_escalates_even_below_30_net_deficit() {
        let t0 = Instant::now();
        let mut wd = ProgressWatchdog::new_at(t0);
        wd.observe(
            "production_stats",
            &json!({
                "items": [
                    {"name": "iron-plate", "produced_per_min": 0.0, "consumed_per_min": 19.0, "net_per_min": -19.0},
                    {"name": "coal", "produced_per_min": 90.0, "consumed_per_min": 66.0, "net_per_min": 24.0}
                ]
            }),
            t0,
        );
        let p_warn = wd
            .maybe_pressure("ai_status", t0 + Duration::from_secs(125))
            .expect("expected WARNING at 2m for iron-plate 0/m total collapse");
        assert_eq!(p_warn["level"], "WARNING");
        assert!(p_warn["blockers"][0].as_str().unwrap().contains("iron-plate COLLAPSED"));
        assert!(p_warn["required_action"].as_str().unwrap().contains("diagnose_product(item='iron-plate')"));
        let p_esc = wd
            .maybe_pressure("ai_status", t0 + Duration::from_secs(305))
            .expect("expected ESCALATED at 5m for iron-plate 0/m total collapse");
        assert_eq!(p_esc["level"], "ESCALATED");
    }

    #[test]
    fn partial_empty_inspects_empty_turrets_fast_escalation_and_construction_backlog_ghosts() {
        let t0 = Instant::now();
        let mut wd = ProgressWatchdog::new_at(t0);
        // 3 consecutive mostly-missing inspect_entity calls (1/8, 0/1, 1/8) trigger READ_ONLY_SPIN_LOOP
        for i in 0..3 {
            wd.observe(
                "inspect_entity",
                &json!({"count": 8, "found_count": 1, "missing_count": 7}),
                t0 + Duration::from_secs(i),
            );
        }
        let p_spin = wd
            .maybe_pressure("inspect_entity", t0 + Duration::from_secs(5))
            .expect("expected READ_ONLY_SPIN_LOOP on repeated 1/8 partial empty inspects");
        assert!(p_spin["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b.as_str().unwrap().contains("READ_ONLY_SPIN_LOOP")));

        // factory_health_check construction_backlog.ghosts + >=5 empty turrets accelerate Channel A
        let mut wd2 = ProgressWatchdog::new_at(t0);
        wd2.observe(
            "factory_health_check",
            &json!({
                "construction_backlog": {"ghosts": 155},
                "empty_turrets": {
                    "total": 9,
                    "samples": [{"position": {"x": 42.0, "y": -18.0}}]
                },
                "low_ammo_turrets": {"total": 15, "unfed_total": 11}
            }),
            t0,
        );
        assert_eq!(wd2.last_known_ghosts, 155);
        let p_tur = wd2
            .maybe_pressure("ai_status", t0 + Duration::from_secs(95))
            .expect("expected ESCALATED at 95s for 9 empty turrets");
        assert_eq!(p_tur["level"], "ESCALATED");
        assert!(p_tur["required_action"].as_str().unwrap().contains("(42,-18)"));
        assert!(p_tur["required_action"].as_str().unwrap().contains("ai_maintenance_sweep"));
    }

    #[test]
    fn zero_bot_planner_orders_arm_empty_roboport_and_uncharted_pollution_escalates() {
        let t0 = Instant::now();
        let mut wd = ProgressWatchdog::new_at(t0);
        // Ordering deconstruction into a 30-roboport network with 0 construction bots must arm Channel G
        // AND must not reset calls_since_physical_work.
        wd.observe(
            "ai_order_deconstruct",
            &json!({
                "ok": true,
                "ordered_count": 6,
                "empty_roboport_warning": true,
                "construction_coverage": {"covered": true, "construction_robots": 0, "roboport_cells": 30}
            }),
            t0,
        );
        assert_eq!(wd.empty_roboport_count, 30);
        assert!(wd.calls_since_physical_work >= 1);
        let p_emp = wd
            .maybe_pressure("ai_status", t0 + Duration::from_secs(50))
            .expect("expected EMPTY_ROBOPORT_NETWORK from 0-bot ai_order_deconstruct");
        assert!(p_emp["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b.as_str().unwrap().contains("EMPTY_ROBOPORT_NETWORK")));

        // High uncharted spawner pollution absorption (>=12000/m) surfaces immediate Warning and Escalated at 3m
        let mut wd2 = ProgressWatchdog::new_at(t0);
        wd2.observe(
            "audit_pollution",
            &json!({
                "uncharted_spawners_absorbing_pollution": true,
                "pollution": {"spawner_absorption_1m": 15064.7}
            }),
            t0,
        );
        let p_pol = wd2
            .maybe_pressure("ai_status", t0 + Duration::from_secs(185))
            .expect("expected ESCALATED UNCHARTED_POLLUTION_RAID_RISK at 185s");
        assert_eq!(p_pol["level"], "ESCALATED");
        assert!(p_pol["blockers"][0]
            .as_str()
            .unwrap()
            .contains("UNCHARTED_POLLUTION_RAID_RISK"));
    }

    #[test]
    fn escalates_immediately_for_silo_in_assembler_power_bridge_and_ai_status_poll_loop() {
        let t0 = Instant::now();
        // 1) Finished rocket-silo sitting inside an assembler triggers immediate CRITICAL!
        let mut wd = ProgressWatchdog::new_at(t0);
        wd.observe(
            "factory_snapshot",
            &json!({
                "rocket_progression": {
                    "silo_researched": true,
                    "silo_count": 0,
                    "silo_ready_in_assembler": {"unit_number": 777, "position": {"x": 12.5, "y": -8.5}},
                    "next_milestone": "PLACE_ROCKET_SILO",
                    "executable_next_step": "Call ai_transfer(unit_number=777, take={'rocket-silo': 1}) NOW!"
                }
            }),
            t0,
        );
        let p_silo = wd
            .maybe_pressure("ai_status", t0 + Duration::from_secs(1))
            .expect("expected immediate CRITICAL when finished rocket-silo sits in assembler");
        assert_eq!(p_silo["level"], "CRITICAL");
        assert!(p_silo["required_action"].as_str().unwrap().contains("777"));

        // 2) Power bridge exact fix command surfaced in Channel A
        let mut wd2 = ProgressWatchdog::new_at(t0);
        wd2.observe(
            "power_networks",
            &json!({
                "no_fuel_boiler_count": 3,
                "primary_network_satisfaction": 1.0,
                "disconnected_bridges": [
                    {"exact_fix_cmd": "ai_wire(wire='copper', from_unit=101, to_unit=202)"}
                ]
            }),
            t0,
        );
        let p_pw = wd2
            .maybe_pressure("ai_status", t0 + Duration::from_secs(95))
            .expect("expected ESCALATED power bridge directive");
        assert!(p_pw["required_action"]
            .as_str()
            .unwrap()
            .contains("ai_wire(wire='copper', from_unit=101, to_unit=202)"));

        // 3) 6 consecutive ai_status polls trigger AI_STATUS_POLL_LOOP
        let mut wd3 = ProgressWatchdog::new_at(t0);
        for i in 0..6 {
            wd3.observe("ai_status", &json!({"walking": true}), t0 + Duration::from_secs(i));
        }
        let p_poll = wd3
            .maybe_pressure("ai_status", t0 + Duration::from_secs(7))
            .expect("expected AI_STATUS_POLL_LOOP warning");
        assert!(p_poll["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b.as_str().unwrap().contains("AI_STATUS_POLL_LOOP")));
    }
}
