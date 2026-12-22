use osd_core::config::{BarRippleConfig, Rgba};
use osd_core::render::Canvas;

#[derive(Clone, Debug)]
pub struct RippleSource {
    pub x0: f32,
    pub t0_ms: i64,
    pub color_low: Rgba,
    pub color_high: Rgba,
    pub amplitude: f32,
    pub speed: f32,
    pub wavelength: f32,
    pub frequency: f32,
    pub wavelength_time_growth: f32,
    pub wavelength_space_growth: f32,
    pub decay_ms: f32,
    pub space_decay: f32,
    pub duration_ms: f32,
    pub stop_fade_ms: f32,
    pub spectrum_min_nm: f32,
    pub spectrum_max_nm: f32,
    pub propagate: bool,
    pub origin_min_x: f32,
    pub origin_max_x: f32,
    height_gain: f32,
    hue_offset: f32,
}

impl RippleSource {
    pub fn new(
        x0: f32,
        t0_ms: i64,
        color_low: Rgba,
        color_high: Rgba,
        amplitude: f32,
        cfg: &BarRippleConfig,
    ) -> Self {
        Self {
            x0,
            t0_ms,
            color_low,
            color_high,
            amplitude: amplitude.clamp(0.05, 2.0),
            speed: cfg.speed,
            wavelength: cfg.initial_wavelength,
            frequency: cfg.frequency,
            wavelength_time_growth: cfg.wavelength_time_growth,
            wavelength_space_growth: cfg.wavelength_space_growth,
            decay_ms: cfg.decay_ms,
            space_decay: cfg.space_decay,
            duration_ms: cfg.duration_ms,
            stop_fade_ms: cfg.stop_fade_ms,
            spectrum_min_nm: cfg.wavelength_min_nm,
            spectrum_max_nm: cfg.wavelength_max_nm,
            propagate: cfg.cross_islands,
            origin_min_x: f32::NEG_INFINITY,
            origin_max_x: f32::INFINITY,
            height_gain: (cfg.max_height / 15.0).clamp(0.25, 2.0),
            hue_offset: rgb_to_hue(color_low),
        }
    }

    /// Top-down circular radial wave sample at global screen coordinates (gx, gy).
    /// Returns (envelope_amplitude, signed_surface_height in -1..1).
    fn sample(&self, gx: f32, gy: f32, cy: f32, now_ms: i64) -> (f32, f32) {
        if !self.propagate && (gx < self.origin_min_x || gx > self.origin_max_x) {
            return (0.0, 0.0);
        }
        let tau_ms = now_ms - self.t0_ms;
        if tau_ms <= 0 || tau_ms as f32 > self.duration_ms {
            return (0.0, 0.0);
        }
        let tau = tau_ms as f32 / 1000.0;
        let dx = gx - self.x0;
        let dy = gy - cy;
        let r = (dx * dx + dy * dy).sqrt();
        let front = self.speed * tau;
        if r > front {
            return (0.0, 0.0);
        }
        let l0 = self.wavelength.max(0.5);
        let kt = self.wavelength_time_growth;
        let ks = self.wavelength_space_growth;
        let radial_phase = if ks > 1e-6 {
            let denom = (1.0 + kt * tau).max(0.001);
            let ratio = (denom + ks * r) / denom;
            (std::f32::consts::TAU / (l0 * ks)) * ratio.ln()
        } else {
            std::f32::consts::TAU * r / (l0 * (1.0 + kt * tau).max(0.001))
        };
        let phase = radial_phase - std::f32::consts::TAU * self.frequency * tau;
        let lambda = l0 * (1.0 + kt * tau + ks * r);
        let edge_lin = ((front - r) / (lambda * 0.55).max(1.0)).clamp(0.0, 1.0);
        let edge = edge_lin * edge_lin * (3.0 - 2.0 * edge_lin);
        let fade_in = (tau_ms as f32 / 35.0).clamp(0.0, 1.0);
        // Smooth physical-damping release: no hard step when the ripple ends.
        let stop_ms = self.stop_fade_ms.max(1.0);
        let end_lin = ((self.duration_ms - tau_ms as f32) / stop_ms).clamp(0.0, 1.0);
        let end_fade = end_lin * end_lin * (3.0 - 2.0 * end_lin);
        let amp = self.amplitude
            * self.height_gain
            * (-tau / (self.decay_ms / 1000.0).max(0.01)).exp()
            * (-r / self.space_decay.max(1.0)).exp()
            * edge
            * fade_in
            * end_fade;
        if amp <= 0.00005 {
            return (0.0, 0.0);
        }
        (amp, phase.sin())
    }

    fn light_color(&self, height: f32) -> (f32, f32, f32) {
        // Height -> continuous visible-light wavelength inside the configured
        // spectral range, phase-shifted per widget so sources stay distinct.
        let t = (0.5 + 0.5 * height + self.hue_offset).rem_euclid(1.0);
        let (lo, hi) = if self.spectrum_max_nm > self.spectrum_min_nm + 1.0 {
            (self.spectrum_min_nm, self.spectrum_max_nm)
        } else {
            (410.0, 690.0)
        };
        let (mut r, mut g, mut b) = wavelength_rgb(lo + (hi - lo) * t);
        let tint = 0.12;
        r = r * (1.0 - tint) + self.color_high.r * tint;
        g = g * (1.0 - tint) + self.color_high.g * tint;
        b = b * (1.0 - tint) + self.color_high.b * tint;
        (r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0))
    }
}

#[derive(Default)]
pub struct RippleField {
    sources: Vec<RippleSource>,
}

impl RippleField {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, source: RippleSource) {
        if self.sources.len() >= 32 {
            self.sources.remove(0);
        }
        self.sources.push(source);
    }

    pub fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }

    pub fn len(&self) -> usize {
        self.sources.len()
    }

    pub fn clear(&mut self) {
        self.sources.clear();
    }

    pub fn prune(&mut self, now_ms: i64) {
        self.sources
            .retain(|s| now_ms - s.t0_ms <= s.duration_ms as i64 + 40);
    }

    /// Draw the top-down ripple height field clipped to one rounded island.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_island(
        &self,
        canvas: &mut Canvas,
        cfg: &BarRippleConfig,
        body_x: f32,
        body_y: f32,
        body_w: f32,
        body_h: f32,
        radius: f32,
        global_body_x: f32,
        now_ms: i64,
        opacity_mul: f32,
        edge_feather: f32,
        edge_min_alpha: f32,
    ) {
        if !cfg.enabled || self.sources.is_empty() || body_w <= 1.0 || body_h <= 1.0 {
            return;
        }
        let scale = canvas.scale;
        let step = scale.round().max(1.0) as i32;
        let pw = canvas.pixmap.width() as i32;
        let ph = canvas.pixmap.height() as i32;
        let x0 = (body_x * scale).round() as i32;
        let y0 = (body_y * scale).round() as i32;
        let w_px = (body_w * scale).round() as i32;
        let h_px = (body_h * scale).round() as i32;
        if w_px <= 0 || h_px <= 0 {
            return;
        }
        let r_px = radius * scale;
        let src_scale = (cfg.opacity * opacity_mul).clamp(0.0, 1.0);
        if src_scale <= 0.0 {
            return;
        }
        let cy_screen = body_y + body_h * 0.5;
        let x_start = x0.max(0);
        let x_end = (x0 + w_px).min(pw);
        let y_start = y0.max(0);
        let y_end = (y0 + h_px).min(ph);
        if x_start >= x_end || y_start >= y_end {
            return;
        }
        let data = canvas.pixmap.data_mut();
        for py in (y_start..y_end).step_by(step as usize) {
            let gy = (py as f32 + step as f32 * 0.5) / scale;
            for px in (x_start..x_end).step_by(step as usize) {
                let lx = (px as f32 + step as f32 * 0.5) / scale;
                let gx = global_body_x + (lx - body_x);
                let mut energy = 0.0f32;
                let mut abs_acc = 0.0f32;
                let mut cr = 0.0f32;
                let mut cg = 0.0f32;
                let mut cb = 0.0f32;
                for s in &self.sources {
                    let (amp, h) = s.sample(gx, gy, cy_screen, now_ms);
                    if amp <= 0.0 {
                        continue;
                    }
                    let (r, g, b) = s.light_color(h);
                    let w = amp;
                    energy += w;
                    abs_acc += w * h.abs();
                    cr += r * w;
                    cg += g * w;
                    cb += b * w;
                }
                if energy <= 0.0005 {
                    continue;
                }
                let inv = 1.0 / energy;
                let ridge = (abs_acc * inv).clamp(0.0, 1.0);
                let en = energy.clamp(0.0, 1.25);
                let color_boost = 0.65 + 0.35 * ridge;
                let sr = (cr * inv) * color_boost;
                let sg = (cg * inv) * color_boost;
                let sb = (cb * inv) * color_boost;
                let base_alpha = src_scale * (0.22 + 0.78 * en.min(1.0)) * (0.55 + 0.45 * ridge);
                if base_alpha <= 0.001 {
                    continue;
                }
                for oy in 0..step {
                    let fy = py + oy;
                    if fy < y0 || fy >= y0 + h_px || fy >= ph {
                        continue;
                    }
                    for ox in 0..step {
                        let fx = px + ox;
                        if fx < x0 || fx >= x0 + w_px || fx >= pw {
                            continue;
                        }
                        let sd = rounded_rect_sd(
                            fx as f32 + 0.5,
                            fy as f32 + 0.5,
                            x0 as f32,
                            y0 as f32,
                            w_px as f32,
                            h_px as f32,
                            r_px,
                        );
                        let clip = (0.5 - sd).clamp(0.0, 1.0);
                        let feather_px = (edge_feather * scale).max(0.001);
                        let edge_mask = smoothstep01((-sd / feather_px).clamp(0.0, 1.0));
                        let ripple_edge = edge_min_alpha.max(0.25);
                        let alpha = base_alpha * clip * (ripple_edge + (1.0 - ripple_edge) * edge_mask);
                        if alpha <= 0.0005 {
                            continue;
                        }
                        let idx = ((fy as u32 * pw as u32) + fx as u32) as usize * 4;
                        if idx + 3 >= data.len() {
                            continue;
                        }
                        let da = data[idx + 3] as f32 / 255.0;
                        let dr = data[idx] as f32 / 255.0;
                        let dg = data[idx + 1] as f32 / 255.0;
                        let db = data[idx + 2] as f32 / 255.0;
                        let na = (da + alpha * (1.0 - da * 0.3)).clamp(0.0, 1.0);
                        let nr = (dr + sr.min(1.0) * alpha).min(na);
                        let ng = (dg + sg.min(1.0) * alpha).min(na);
                        let nb = (db + sb.min(1.0) * alpha).min(na);
                        data[idx] = (nr * 255.0).round().clamp(0.0, 255.0) as u8;
                        data[idx + 1] = (ng * 255.0).round().clamp(0.0, 255.0) as u8;
                        data[idx + 2] = (nb * 255.0).round().clamp(0.0, 255.0) as u8;
                        data[idx + 3] = (na * 255.0).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }
}

fn rgb_to_hue(c: Rgba) -> f32 {
    let r = c.r.clamp(0.0, 1.0);
    let g = c.g.clamp(0.0, 1.0);
    let b = c.b.clamp(0.0, 1.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    if d <= 1e-5 {
        return 0.0;
    }
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h / 6.0).rem_euclid(1.0)
}

fn wavelength_rgb(nm: f32) -> (f32, f32, f32) {
    let nm = nm.clamp(380.0, 750.0);
    let (mut r, mut g, mut b) = (0.0f32, 0.0f32, 0.0f32);
    if nm < 440.0 {
        r = (440.0 - nm) / 60.0;
        b = 1.0;
    } else if nm < 490.0 {
        g = (nm - 440.0) / 50.0;
        b = 1.0;
    } else if nm < 510.0 {
        g = 1.0;
        b = (510.0 - nm) / 20.0;
    } else if nm < 580.0 {
        r = (nm - 510.0) / 70.0;
        g = 1.0;
    } else if nm < 645.0 {
        r = 1.0;
        g = (645.0 - nm) / 65.0;
    } else {
        r = 1.0;
        g = 0.0;
    }
    let edge = if nm < 420.0 {
        (nm - 380.0) / 40.0
    } else if nm > 700.0 {
        (750.0 - nm) / 50.0
    } else {
        1.0
    };
    let (r, g, b) = (r * edge, g * edge, b * edge);
    let mix = 0.12;
    (
        (r * (1.0 - mix) + mix).clamp(0.0, 1.0),
        (g * (1.0 - mix) + mix).clamp(0.0, 1.0),
        (b * (1.0 - mix) + mix).clamp(0.0, 1.0),
    )
}

fn rounded_rect_sd(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    let hx = w * 0.5;
    let hy = h * 0.5;
    let r = r.clamp(0.0, hx.min(hy));
    let qx = (px - cx).abs() - (hx - r);
    let qy = (py - cy).abs() - (hy - r);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - r
}

fn smoothstep01(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}
