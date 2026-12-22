use osd_core::config::{BarRippleConfig, Rgba};
use osd_core::render::Canvas;

#[derive(Clone, Debug)]
pub struct RippleSource {
    pub x0: f32,
    pub t0_ms: i64,
    pub color_low: Rgba,
    pub color_high: Rgba,
    pub amplitude: f32,
    pub wavelength_scale: f32,
    pub speed_scale: f32,
    pub decay_scale: f32,
    hue_offset: f32,
}

impl RippleSource {
    pub fn new(x0: f32, t0_ms: i64, color_low: Rgba, color_high: Rgba, amplitude: f32) -> Self {
        Self {
            x0,
            t0_ms,
            color_low,
            color_high,
            amplitude: amplitude.clamp(0.05, 2.0),
            wavelength_scale: 1.0,
            speed_scale: 1.0,
            decay_scale: 1.0,
            hue_offset: rgb_to_hue(color_low),
        }
    }

    /// Top-down 2D radial wave sample at global screen coordinates (gx, gy).
    /// Returns (envelope_amplitude, signed_surface_height in -1..1).
    fn sample(&self, gx: f32, gy: f32, cy: f32, now_ms: i64, cfg: &BarRippleConfig) -> (f32, f32) {
        let tau_ms = now_ms - self.t0_ms;
        if tau_ms <= 0 || tau_ms as f32 > cfg.duration_ms {
            return (0.0, 0.0);
        }
        let tau = tau_ms as f32 / 1000.0;
        let dx = gx - self.x0;
        let dy = gy - cy;
        let r = (dx * dx + dy * dy).sqrt();
        let front = cfg.speed * self.speed_scale * tau;
        if r > front {
            return (0.0, 0.0);
        }
        let l0 = (cfg.initial_wavelength * self.wavelength_scale).max(0.5);
        let kt = cfg.wavelength_time_growth;
        let ks = cfg.wavelength_space_growth;
        let mut phase = if ks > 1e-6 {
            let denom = (1.0 + kt * tau).max(0.001);
            let ratio = (denom + ks * r) / denom;
            (std::f32::consts::TAU / (l0 * ks)) * ratio.ln()
        } else {
            std::f32::consts::TAU * r / (l0 * (1.0 + kt * tau).max(0.001))
        };
        // Slow cross-flow distortion keeps the caustic bands drifting organically
        // instead of looking like a static cross-section profile.
        phase += 0.42 * (0.052 * gx + 0.105 * gy + tau * 1.45).sin()
            + 0.22 * (0.031 * gx - 0.081 * gy - tau * 1.05).sin();
        let lambda = l0 * (1.0 + kt * tau + ks * r);
        let edge = ((front - r) / (lambda * 0.55).max(1.0)).clamp(0.0, 1.0);
        let fade_in = (tau_ms as f32 / 35.0).clamp(0.0, 1.0);
        let end_fade = ((cfg.duration_ms - tau_ms as f32) / 260.0).clamp(0.0, 1.0);
        let height_gain = (cfg.max_height / 15.0).clamp(0.25, 2.0);
        let amp = self.amplitude
            * height_gain
            * (-tau / (cfg.decay_ms / 1000.0 * self.decay_scale).max(0.01)).exp()
            * (-r / cfg.space_decay.max(1.0)).exp()
            * edge
            * fade_in
            * end_fade;
        if amp <= 0.0015 {
            return (0.0, 0.0);
        }
        (amp, phase.sin())
    }

    fn light_color(&self, height: f32) -> (f32, f32, f32) {
        // Height -> continuous visible-light wavelength (violet -> red),
        // phase-shifted per widget so overlapping ripples remain distinguishable.
        let t = (0.5 + 0.5 * height + self.hue_offset).rem_euclid(1.0);
        let (mut r, mut g, mut b) = wavelength_rgb(410.0 + 280.0 * t);
        // Blend a little of the widget's configured highlight tint so each
        // component still has its own character.
        let tint = 0.18;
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
        if self.sources.len() >= 24 {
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

    pub fn prune(&mut self, now_ms: i64, cfg: &BarRippleConfig) {
        self.sources
            .retain(|s| now_ms - s.t0_ms <= cfg.duration_ms as i64 + 20);
    }

    /// Draw the top-down ripple height field clipped to one rounded island.
    /// Coordinates are in the island surface's logical space; `global_body_x`
    /// maps local pixels to global screen x so waves continue across islands.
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
                    let (amp, h) = s.sample(gx, gy, cy_screen, now_ms, cfg);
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
                let mut sr = (cr * inv) * color_boost;
                let mut sg = (cg * inv) * color_boost;
                let mut sb = (cb * inv) * color_boost;
                // Translucent water body: visible across the envelope, brighter on crests.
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
                        let clip = rounded_rect_coverage(
                            fx as f32 + 0.5,
                            fy as f32 + 0.5,
                            x0 as f32,
                            y0 as f32,
                            w_px as f32,
                            h_px as f32,
                            r_px,
                        );
                        let alpha = base_alpha * clip;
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
                        sr = sr.min(1.0);
                        sg = sg.min(1.0);
                        sb = sb.min(1.0);
                        let nr = (dr + sr * alpha).min(na);
                        let ng = (dg + sg * alpha).min(na);
                        let nb = (db + sb * alpha).min(na);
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

/// Smooth visible-spectrum RGB approximation (wavelength in nm).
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
    // Soften extreme edges and mix a touch of white for a translucent-water look.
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

fn rounded_rect_coverage(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    let hx = w * 0.5;
    let hy = h * 0.5;
    let r = r.clamp(0.0, hx.min(hy));
    let qx = (px - cx).abs() - (hx - r);
    let qy = (py - cy).abs() - (hy - r);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let dist = outside + qx.max(qy).min(0.0) - r;
    (0.5 - dist).clamp(0.0, 1.0)
}
