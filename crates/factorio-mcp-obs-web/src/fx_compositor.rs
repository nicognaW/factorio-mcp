//! Shared GPU WGSL shader compositor (`rune-fx`) for BOTH desktop `factorio-mcp-gui`
//! and browser WASM `factorio-mcp-obs-web` (WebGPU / WebGL2).
//!
//! Renders composable GPU shaders directly into `El::effect(mark)` slots in painter order:
//! - Ambient industrial cyber-aurora backdrop
//! - Expanding emerald radar pulse ring on the LIVE beacon
//! - Travelling electric charge border on the Power Core gauge (amber normal / crimson crisis)
//! - Diagonal holographic shimmer sweep across the Research progress bar & Active Mission progress
//! - Flowing tri-color Aura Glow around the Active High-Level Mission spotlight
//! - Breathing crimson Neon Glow around P0 Factory Alerts
//! - Subtle blueprint-cyan edge bloom on the 2D CAD / Tactical Radar viewport
//! - Luminous cyan-violet rim glow on the 5-Lane Swimlane Timeline

use rune::compose::{Compositor, DeviceKey, Frame};
use rune::render::{EffectPhase, EffectSite, KIND_EFFECT};
use rune_fx::{
    AuroraParams, ElectricParams, ElectricStyle, Fx, FxFrame, FxLayer, FxOptions, FxRenderer,
    FxSlot, GlowParams, GlowStyle, PulseParams, PulseStyle, Shape, ShimmerParams, rgb,
};

pub const FX_AURORA_BG: u32 = 101;
pub const FX_BEACON_RADAR: u32 = 102;
pub const FX_POWER_CHARGED: u32 = 103;
pub const FX_RESEARCH_SHIMMER: u32 = 104;
pub const FX_MISSION_AURA: u32 = 105;
pub const FX_ALERT_NEON: u32 = 106;
pub const FX_STAGE_GLOW: u32 = 107;
pub const FX_POWER_CRISIS: u32 = 108;
pub const FX_SWIM_GLOW: u32 = 109;

pub struct DeckCompositor<S> {
    fx: Option<(DeviceKey, FxRenderer)>,
    active: bool,
    is_active: fn(&S) -> bool,
    is_transparent: fn(&S) -> bool,
}

impl<S> DeckCompositor<S> {
    pub fn new(is_active: fn(&S) -> bool) -> Self {
        Self {
            fx: None,
            active: true,
            is_active,
            is_transparent: |_| false,
        }
    }

    pub fn with_transparent(mut self, is_transparent: fn(&S) -> bool) -> Self {
        self.is_transparent = is_transparent;
        self
    }
}

fn build_fx(mark: u32) -> Option<Fx> {
    match mark {
        FX_AURORA_BG => Some(Fx::aurora(AuroraParams {
            a: rgb(0x0c4a6e),
            b: rgb(0x1d4ed8),
            c: rgb(0xb45309),
            scale: 185.0,
            speed: 0.16,
            intensity: 0.24,
            feather: 26.0,
        })),
        FX_BEACON_RADAR => Some(Fx::pulse(PulseParams {
            style: PulseStyle::Radar,
            color: rgb(0x10b981),
            core: rgb(0x6ee7b7),
            count: 2,
            period: 2.2,
            reach: 11.0,
            width: 1.5,
            intensity: 0.90,
            ..Default::default()
        })),
        FX_POWER_CRISIS => Some(Fx::electric(ElectricParams {
            style: ElectricStyle::Border,
            color: rgb(0xef4444),
            core: rgb(0xfef2f2),
            cool: rgb(0xf97316),
            amplitude: 3.2,
            frequency: 2.6,
            speed: 3.4,
            core_width: 0.7,
            intensity: 0.92,
            glow: 5.5,
            strands: 2,
            forks: 0.35,
            ..Default::default()
        })),
        FX_POWER_CHARGED => Some(Fx::electric(ElectricParams {
            style: ElectricStyle::Charged,
            color: rgb(0xf59e0b),
            core: rgb(0xfef3c7),
            cool: rgb(0x38bdf8),
            amplitude: 2.2,
            frequency: 2.0,
            speed: 1.8,
            core_width: 0.65,
            intensity: 0.80,
            glow: 4.5,
            strands: 1,
            forks: 0.18,
            ..Default::default()
        })),
        FX_RESEARCH_SHIMMER => Some(Fx::shimmer(ShimmerParams {
            color: rgb(0xbae6fd),
            base: rgb(0x06b6d4),
            base_alpha: 0.0,
            period: 2.2,
            band: 44.0,
            angle: 0.34,
            intensity: 0.48,
            use_mask: false,
            pause: 0.35,
            feather: 6.0,
        })),
        FX_MISSION_AURA => Some(Fx::glow(GlowParams {
            style: GlowStyle::Aura,
            color: rgb(0x22d3ee),
            core: rgb(0xf59e0b),
            third: rgb(0xa78bfa),
            radius: 13.0,
            intensity: 0.78,
            inner: 0.28,
            rim_width: 1.8,
            aura_speed: 0.32,
            breathe: 0.12,
            breathe_period: 3.6,
            ..Default::default()
        })),
        FX_ALERT_NEON => Some(Fx::glow(GlowParams {
            style: GlowStyle::Neon,
            color: rgb(0xef4444),
            core: rgb(0xfecaca),
            radius: 11.0,
            intensity: 0.88,
            inner: 0.25,
            breathe: 0.32,
            breathe_period: 1.6,
            ..Default::default()
        })),
        FX_STAGE_GLOW => Some(Fx::glow(GlowParams {
            style: GlowStyle::Soft,
            color: rgb(0x38bdf8),
            core: rgb(0x7dd3fc),
            radius: 12.0,
            intensity: 0.34,
            inner: 0.10,
            breathe: 0.08,
            breathe_period: 4.5,
            ..Default::default()
        })),
        FX_SWIM_GLOW => Some(Fx::glow(GlowParams {
            style: GlowStyle::Aura,
            color: rgb(0x22d3ee),
            core: rgb(0xa78bfa),
            third: rgb(0x38bdf8),
            radius: 10.0,
            intensity: 0.52,
            inner: 0.14,
            rim_width: 1.3,
            aura_speed: 0.24,
            breathe: 0.08,
            breathe_period: 4.2,
            ..Default::default()
        })),
        _ => None,
    }
}

fn unpack_effect_mark(i: &rune::render::Instance, fallback: u32) -> u32 {
    let packed = (i.border[0] as u32 & 0xFFFF) | ((i.border[1] as u32 & 0xFFFF) << 16);
    if packed != 0 { packed } else { fallback }
}

impl<S: 'static> Compositor<S> for DeckCompositor<S> {
    fn animating(&self) -> bool {
        self.active
    }

    fn render(&mut self, f: &mut Frame<'_, S>) {
        self.active = (self.is_active)(&f.rt.state);

        let marks = &f.rt.marks;
        let slots: Vec<(u32, rune::render::Instance, u32)> = f
            .rt
            .instances
            .iter()
            .enumerate()
            .filter(|(_, i)| i.params[1] == KIND_EFFECT)
            .map(|(n, i)| {
                let m = unpack_effect_mark(i, marks.get(n).copied().unwrap_or(0));
                (n as u32, *i, m)
            })
            .collect();

        if slots.is_empty() {
            f.draw_ui();
            return;
        }

        let (device, queue, size) = (f.device, f.queue, f.size);
        // `rune-fx` shaders read instance & table data via storage buffers (WebGPU / Metal / Vulkan / DX12).
        // On legacy WebGL2 fallback (0 vertex storage buffers), gracefully render crisp Rune UI without FX.
        if device.limits().max_storage_buffers_per_shader_stage < 2 {
            let clear = if (self.is_transparent)(&f.rt.state) {
                [0.0, 0.0, 0.0, 0.0]
            } else {
                f.rt.clear_color()
            };
            f.ui.prepare(device, queue, &mut f.rt.text.atlas, &f.rt.instances, size);
            f.ui.draw(f.encoder, f.target, clear);
            return;
        }
        let dev_key = f.device_key();
        let need_init = self.fx.as_ref().is_none_or(|(k, _)| *k != dev_key);
        if need_init {
            let mut renderer = FxRenderer::new(device, f.format, FxOptions::default());
            // Always register Rgba16Float (including on WebGPU wasm32) because Rune's
            // draw_with_backdrop intermediate target uses Rgba16Float; omitting this caused
            // a frame-1 `FxRenderer::add_format first` panic when WebGPU was active in OBS/Chrome.
            renderer.add_format(device, wgpu::TextureFormat::Rgba16Float);
            self.fx = Some((dev_key, renderer));
        }
        let (_, fx) = self.fx.as_mut().expect("fx renderer");
        fx.set_srgb_blend(f.srgb_blend());

        let t = if f.rt.t <= 0.001 { 1.45_f32 } else { f.rt.t as f32 };

        let mut layers: Vec<FxLayer> = Vec::with_capacity(slots.len());
        let mut placements: Vec<FxSlot> = Vec::with_capacity(slots.len());
        let mut layer_by_inst: Vec<(u32, usize)> = Vec::with_capacity(slots.len());

        for (inst_idx, inst, mark) in &slots {
            let Some(effect) = build_fx(*mark) else {
                continue;
            };
            let k = inst.params[3].max(0.5);
            let [x, y, w, h] = inst.rect.map(|v| v / k);
            let r = inst.radii.iter().fold(0.0_f32, |a, v| a.max(v.abs())) / k;
            let shape = Shape::rounded(x, y, w, h, r);
            let layer_idx = layers.len();
            layers.push(effect.on(shape).at(t).seed((*mark).max(1)));
            placements.push(FxSlot::default().scale(k).clip(inst.clip, inst.fade));
            layer_by_inst.push((*inst_idx, layer_idx));
        }

        fx.prepare_with_slots(
            device,
            queue,
            &FxFrame {
                viewport: [size.0, size.1],
                scale: 1.0,
                layers: &layers,
                backdrop: None,
                sources: &[],
            },
            &placements,
        );

        let clear = if (self.is_transparent)(&f.rt.state) {
            [0.0, 0.0, 0.0, 0.0]
        } else {
            f.rt.clear_color()
        };
        f.ui.prepare(device, queue, &mut f.rt.text.atlas, &f.rt.instances, size);
        f.ui.draw_with_backdrop(
            f.encoder,
            f.target,
            clear,
            &mut |phase, site: &EffectSite<'_>| match phase {
                EffectPhase::Backdrop(enc) => {
                    if let (Some(bd), Some(&(_, k))) = (
                        site.backdrop,
                        layer_by_inst.iter().find(|(at, _)| *at == site.index),
                    ) {
                        fx.blur_backdrop(device, queue, enc, bd, k);
                    }
                }
                EffectPhase::Draw(pass) => {
                    if let Some(&(_, k)) = layer_by_inst.iter().find(|(at, _)| *at == site.index) {
                        fx.draw_layer_in(pass, site.format, site.origin, k);
                    }
                }
            },
        );
    }
}
