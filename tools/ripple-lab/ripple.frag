// cosmic-meta-osd ripple + edge-fade UI lab
// Live-edit this file while glslViewer is open; saving reloads the shader.
//
// This lab previews the *visual design* of the bar islands:
//   - top-down circular water ripples
//   - continuous height -> visible-light wavelength (blue -> violet neon for CPU)
//   - feathered translucent island edges + soft shadow
// It uses the same formula family as the Rust implementation so parameters
// tuned here can be ported directly to bar-ripple / osd-bar.

#ifdef GL_ES
precision highp float;
#endif

uniform sampler2D u_tex0;      // screenshot / window backdrop behind the bar
uniform vec2 u_resolution;
uniform float u_time;

// ============================================================
// TUNABLE DESIGN PARAMETERS (edit + save -> live reload)
// ============================================================

// --- Island geometry (logical px at 1536-wide reference) ---
const float BAR_TOP = -5.0;         // whole bar shifted up (anchor = click dot)
const float BAR_HEIGHT = 39.0;
const float LEFT_WIDTH = 310.0;
const float CENTER_WIDTH = 100.0;
const float RIGHT_WIDTH = 500.0;
const float LEFT_OVERFLOW = -5.0;   // left island extends past left edge
const float RIGHT_OVERFLOW = -5.0;  // right island extends past right edge
const float ISLAND_RADIUS = 18.0;

// --- Edge feather / subtlety ---
const float EDGE_FEATHER = 12.0;    // px: background becomes more transparent near rim
const float EDGE_MIN_ALPHA = 0.15;  // 0..1 fraction of background alpha at rim
const float BG_ALPHA = 0.55;        // center background opacity
const vec3  BG_COLOR = vec3(0.070, 0.075, 0.094);
const float SHADOW_ALPHA = 0.24;    // soft shadow strength
const float SHADOW_SOFTNESS = 10.0; // px feather outside island
const float SHADOW_OFFSET_Y = 3.0;

const float RIPPLE_EDGE_FADE = 1.0; // 1 = ripple fades with edge mask
const float TEXT_ALPHA = 0.90;

// --- Ripple source / motion ---
// Source is relative to the CPU content-center anchor (content anchor x ~= 1318).
const vec2  CPU_ANCHOR = vec2(1295.0, BAR_TOP + BAR_HEIGHT * 0.5);
const vec2  SOURCE_OFFSET = vec2(0.0, 4.0); // relative to CPU content center
const float PULSE_PERIOD = 4.5;     // seconds between test pulses
const float PULSE_DURATION = 4.2;   // seconds a ripple lives

// --- Ripple wave parameters (CPU starting point: long wavelength / neon) ---
const float INITIAL_WAVELENGTH = 58.0; // px, spatial wavelength
const float FREQUENCY = 4.4;           // Hz, temporal frequency
const float FRONT_SPEED = 230.0;       // px/s, wavefront expansion
const float WAVELENGTH_GROWTH_T = 0.70;
const float WAVELENGTH_GROWTH_R = 0.008;
const float DECAY_TIME = 1.50;         // s, temporal amplitude decay
const float SPACE_DECAY = 650.0;       // px, spatial amplitude decay
const float AMPLITUDE = 1.0;

// --- Spectral map: height maps continuously between these wavelengths ---
// from > to is allowed (blue -> violet as height increases).
const float SPECTRAL_FROM_NM = 470.0;  // blue at low height
const float SPECTRAL_TO_NM   = 405.0;  // violet at high height
const float WHITE_MIX = 0.02;          // neon: almost no white desaturation
const float BRIGHTNESS = 1.25;
const float RIPPLE_OPACITY = 0.58;

// ============================================================

const float PI = 3.14159265359;
const float TAU = 6.28318530718;

float sdRoundBox(vec2 p, vec2 half_size, float r) {
    vec2 q = abs(p) - half_size + vec2(r);
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

// Smooth visible-spectrum approximation (nm -> RGB).
vec3 wavelength_rgb(float nm) {
    nm = clamp(nm, 380.0, 750.0);
    vec3 c = vec3(0.0);
    if (nm < 440.0) {
        c = vec3((440.0 - nm) / 60.0, 0.0, 1.0);
    } else if (nm < 490.0) {
        c = vec3(0.0, (nm - 440.0) / 50.0, 1.0);
    } else if (nm < 510.0) {
        c = vec3(0.0, 1.0, (510.0 - nm) / 20.0);
    } else if (nm < 580.0) {
        c = vec3((nm - 510.0) / 70.0, 1.0, 0.0);
    } else if (nm < 645.0) {
        c = vec3(1.0, (645.0 - nm) / 65.0, 0.0);
    } else {
        c = vec3(1.0, 0.0, 0.0);
    }
    float edge = 1.0;
    if (nm < 420.0) edge = (nm - 380.0) / 40.0;
    if (nm > 700.0) edge = (750.0 - nm) / 50.0;
    c *= max(edge, 0.0);
    c = mix(c, vec3(1.0), WHITE_MIX);
    return clamp(c * BRIGHTNESS, 0.0, 2.0);
}

// One circular ripple sample; returns (envelope amplitude, signed height).
vec2 ripple_sample(vec2 p, vec2 source, float tau) {
    if (tau <= 0.0 || tau > PULSE_DURATION) return vec2(0.0);
    float front = FRONT_SPEED * tau;
    vec2 d = p - source;
    float r = length(d);
    if (r > front) return vec2(0.0);

    float lambda = INITIAL_WAVELENGTH *
        (1.0 + WAVELENGTH_GROWTH_T * tau + WAVELENGTH_GROWTH_R * r);
    float radial_phase;
    if (WAVELENGTH_GROWTH_R > 1e-6) {
        float denom = max(1.0 + WAVELENGTH_GROWTH_T * tau, 0.001);
        float ratio = (denom + WAVELENGTH_GROWTH_R * r) / denom;
        radial_phase = (TAU / (INITIAL_WAVELENGTH * WAVELENGTH_GROWTH_R)) * log(ratio);
    } else {
        radial_phase = TAU * r / (INITIAL_WAVELENGTH * (1.0 + WAVELENGTH_GROWTH_T * tau));
    }
    float phase = radial_phase - TAU * FREQUENCY * tau;

    float edge = clamp((front - r) / max(lambda * 0.55, 1.0), 0.0, 1.0);
    float fade_in = clamp(tau / 0.035, 0.0, 1.0);
    float fade_out = clamp((PULSE_DURATION - tau) / 0.26, 0.0, 1.0);
    float amp = AMPLITUDE
        * exp(-tau / max(DECAY_TIME, 0.01))
        * exp(-r / max(SPACE_DECAY, 1.0))
        * edge * fade_in * fade_out;
    if (amp <= 0.001) return vec2(0.0);
    return vec2(amp, sin(phase));
}

// Ripple preview: returns RGB (premultiplied-ish additive contribution).
vec3 eval_ripple(vec2 p, float edge_mask) {
    float tau = mod(u_time + 1.2, PULSE_PERIOD);
    vec2 source = CPU_ANCHOR + SOURCE_OFFSET;
    vec2 s = ripple_sample(p, source, tau);
    if (s.x <= 0.0) return vec3(0.0);

    float h = s.y;
    float t = clamp(0.5 + 0.5 * h, 0.0, 1.0);
    float nm = mix(SPECTRAL_FROM_NM, SPECTRAL_TO_NM, t);
    vec3 c = wavelength_rgb(nm);

    float ridge = abs(h);
    float alpha = RIPPLE_OPACITY * (0.28 + 0.72 * s.x) * (0.55 + 0.45 * ridge);
    alpha *= mix(1.0, edge_mask, RIPPLE_EDGE_FADE);
    return c * alpha;
}

// Prototype island background + feather + ripple + placeholder text bars.
vec3 island_layer(vec3 bg, vec2 p, vec2 center, vec2 half_size,
                  float edge_feather_px, bool with_ripple) {
    float radius = ISLAND_RADIUS;
    float sd = sdRoundBox(p - center, half_size, radius);

    // Soft shadow outside the island
    vec2 sp = p - center - vec2(0.0, SHADOW_OFFSET_Y);
    float sd_shadow = sdRoundBox(sp, half_size, radius);
    float shadow = SHADOW_ALPHA * (1.0 - smoothstep(-SHADOW_SOFTNESS, SHADOW_SOFTNESS, sd_shadow));
    vec3 col = mix(bg, vec3(0.0), shadow);

    // Anti-aliased island coverage
    float inside = 1.0 - smoothstep(-1.0, 1.0, sd);
    if (inside <= 0.0) return col;

    // Edge feather: alpha rises smoothly from rim to interior
    float feath = max(edge_feather_px, 0.5);
    float edge_mask = smoothstep(0.0, feath, -sd);
    float alpha = BG_ALPHA * inside * mix(EDGE_MIN_ALPHA, 1.0, edge_mask);
    col = mix(col, BG_COLOR, alpha);

    if (with_ripple) {
        col += eval_ripple(p, inside * mix(0.25, 1.0, edge_mask));
    }

    // Placeholder text/content bars clipped inside the island (text stays crisp,
    // never multiplied by the background edge fade).
    float text_mask = inside;
    // simple rows of content bars
    float line1 = smoothstep(1.5, 0.5, sdRoundBox(p - center + vec2(0.0, 7.0),
        vec2(half_size.x * 0.72, 1.8), 1.8));
    float line2 = smoothstep(1.5, 0.5, sdRoundBox(p - center + vec2(0.0, -7.0),
        vec2(half_size.x * 0.46, 1.5), 1.5));
    float text = max(line1, line2) * text_mask;
    // Avoid covering whole island with placeholder bars: only sample sparse strips
    float strips = step(0.5, fract((p.x - center.x) / 19.0));
    strips = mix(0.55, 1.0, strips);
    col = mix(col, vec3(0.93), clamp(text * strips * TEXT_ALPHA, 0.0, 1.0));

    return col;
}

void main() {
    vec2 frag = gl_FragCoord.xy;
    // Background texture (screenshot under the bar); orientation upright.
    vec2 uv = vec2(frag.x / u_resolution.x, frag.y / u_resolution.y);
    vec3 bg = texture2D(u_tex0, uv).rgb;

    // Logical reference coordinates, scaled to fit the preview window width.
    float scale = u_resolution.x / 1536.0;
    // Logical coordinates are top-down so BAR_TOP / offsets match config.json.
    vec2 p = vec2(frag.x, u_resolution.y - frag.y) / scale;
    float H = u_resolution.y / scale;

    // A little darkening so pale header regions still show translucency effects.
    bg *= 0.92;

    // Left island: extends slightly off left edge; content box starts at 5px.
    vec2 left_half = vec2(LEFT_WIDTH * 0.5, BAR_HEIGHT * 0.5);
    vec2 left_center = vec2(LEFT_OVERFLOW + LEFT_WIDTH * 0.5, BAR_TOP + BAR_HEIGHT * 0.5);
    bg = island_layer(bg, p, left_center, left_half, EDGE_FEATHER, false);

    // Center island: centered around screen center.
    vec2 center_half = vec2(CENTER_WIDTH * 0.5, BAR_HEIGHT * 0.5);
    vec2 center_center = vec2(1536.0 * 0.5, BAR_TOP + BAR_HEIGHT * 0.5);
    bg = island_layer(bg, p, center_center, center_half, EDGE_FEATHER, false);

    // Right island: extends slightly off right edge.
    vec2 right_half = vec2(RIGHT_WIDTH * 0.5, BAR_HEIGHT * 0.5);
    vec2 right_center = vec2(1536.0 - RIGHT_OVERFLOW - RIGHT_WIDTH * 0.5,
                             BAR_TOP + BAR_HEIGHT * 0.5);
    bg = island_layer(bg, p, right_center, right_half, EDGE_FEATHER, true);

    gl_FragColor = vec4(clamp(bg, 0.0, 1.0), 1.0);
}
