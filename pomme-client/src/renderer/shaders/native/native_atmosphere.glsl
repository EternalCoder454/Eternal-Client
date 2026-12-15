// Eternal native shader: the overworld sky, the atmospheric fog and the
// clouds, all in linear HDR. Include after native_common.glsl; the including
// pass's set 1 must carry the SkyParams buffer at binding 2 (`atmosphere.rs`
// mirrors it). Clean-room: a gradient from the frame's sky colours with
// sunset bands, a procedural sun, moon and stars, soft layered clouds
// (cloud style A) and a short raymarch through a cloud slab (cloud style B).
#ifndef NATIVE_ATMOSPHERE_GLSL
#define NATIVE_ATMOSPHERE_GLSL

// Eternal: a pass whose set 1 is taken (the water pass) moves it here.
#ifndef NATIVE_SKY_SET
#define NATIVE_SKY_SET 1
#endif
layout(set = NATIVE_SKY_SET, binding = 2) uniform SkyParams {
    vec4 cloud;  // x style (0 off, 1 blocky, 2 volumetric), y march steps, z base height, w thickness
    vec4 sky;    // x coverage bias, y wind speed (blocks per second), zw unused
    vec4 grid;   // xy the vanilla cloud map's size in cells (0: none loaded)
    uvec4 cloud_bits[512]; // the map, one bit per cell, row by row
};

const float PI = 3.14159265;

// ---- noise -------------------------------------------------------------

uint pcg(uint v) {
    uint s = v * 747796405u + 2891336289u;
    uint w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return (w >> 22u) ^ w;
}

float hash2(ivec2 p) {
    return float(pcg(uint(p.x) ^ pcg(uint(p.y) + 0x9e3779b9u))) * (1.0 / 4294967295.0);
}

float hash3(ivec3 p) {
    return float(pcg(uint(p.x) ^ pcg(uint(p.y) ^ pcg(uint(p.z) + 0x85ebca6bu)))) * (1.0 / 4294967295.0);
}

vec3 hash3v(ivec3 p) {
    uint h = pcg(uint(p.x) ^ pcg(uint(p.y) ^ pcg(uint(p.z) + 0x27d4eb2fu)));
    uint h2 = pcg(h);
    uint h3 = pcg(h2);
    return vec3(h, h2, h3) * (1.0 / 4294967295.0);
}

float vnoise2(vec2 p) {
    vec2 i = floor(p);
    vec2 f = fract(p);
    vec2 u = f * f * (3.0 - 2.0 * f);
    ivec2 c = ivec2(i);
    return mix(mix(hash2(c), hash2(c + ivec2(1, 0)), u.x),
               mix(hash2(c + ivec2(0, 1)), hash2(c + ivec2(1, 1)), u.x), u.y);
}

float vnoise3(vec3 p) {
    vec3 i = floor(p);
    vec3 f = fract(p);
    vec3 u = f * f * (3.0 - 2.0 * f);
    ivec3 c = ivec3(i);
    float a = mix(mix(hash3(c), hash3(c + ivec3(1, 0, 0)), u.x),
                  mix(hash3(c + ivec3(0, 1, 0)), hash3(c + ivec3(1, 1, 0)), u.x), u.y);
    float b = mix(mix(hash3(c + ivec3(0, 0, 1)), hash3(c + ivec3(1, 0, 1)), u.x),
                  mix(hash3(c + ivec3(0, 1, 1)), hash3(c + ivec3(1, 1, 1)), u.x), u.y);
    return mix(a, b, u.z);
}

// Three octaves, 0..~0.9.
float fbm2(vec2 p) {
    float a = 0.5, s = 0.0;
    for (int i = 0; i < 3; i++) {
        s += a * vnoise2(p);
        p = p * 2.03 + vec2(17.1, 9.2);
        a *= 0.5;
    }
    return s;
}

float fbm2_cheap(vec2 p) {
    return 0.6 * vnoise2(p) + 0.4 * vnoise2(p * 2.1 + vec2(5.3, 1.7));
}

// ---- the sky -----------------------------------------------------------

float sun_height() { return sun_dir.w; }

// The moon's phase as the angle between the sun and the moon seen from the
// earth: 0 full, pi new (the frame carries vanilla's 0..7 in sky_horizon.w).
float moon_phase_angle() { return sky_horizon.w * (PI * 0.25); }
// How much of the moon's face is lit, 0 (new) to 1 (full).
float moon_lit_fraction() { return 0.5 + 0.5 * cos(moon_phase_angle()); }

// The sky's colour with no sun, moon, stars or clouds: the gradient from the
// horizon colour to the zenith, a warm band at sunset and a deep blue night.
vec3 native_sky_base(vec3 dir) {
    float day = light_color.w;
    float up = clamp(dir.y, 0.0, 1.0);
    float sh = sun_dir.w;
    // Deeper, bluer overhead and a pale, slightly warm haze at the horizon.
    vec3 zen = sky_zenith.rgb * vec3(0.46, 0.62, 0.95);
    float hl = luma(sky_horizon.rgb);
    vec3 hor = mix(sky_horizon.rgb, vec3(hl) * vec3(1.06, 1.02, 1.0) * 1.12, 0.50 * smoothstep(0.0, 0.35, sh));
    // Low sun: the dome above darkens and loses its blue.
    float low = 1.0 - smoothstep(0.0, 0.45, sh);
    zen = mix(zen, vec3(luma(zen)) * vec3(0.98, 0.92, 1.0), 0.5 * low) * mix(1.0, 0.55, low);
    vec3 col = mix(hor, zen, pow(up, 0.42));
    col *= 1.0 - 0.3 * clamp(-dir.y * 4.0, 0.0, 1.0);
    // Night: vanilla's sky goes black; give it a faint deep blue.
    col += (1.0 - day) * mix(vec3(0.0070, 0.0098, 0.0210), vec3(0.0012, 0.0022, 0.0065), pow(up, 0.5));

    // Sunrise and sunset: a broad orange-gold band around the sun's azimuth
    // at the horizon, and a muted rose wash higher up.
    float k = (1.0 - smoothstep(0.0, 0.42, abs(sh))) * smoothstep(-0.28, -0.02, sh);
    float strength = k * (1.0 + 0.4 * style.x) * (1.0 - 0.8 * time_rain.y);
    vec2 saz = normalize(vec2(sun_dir.x, sun_dir.z) + vec2(1e-4, 0.0));
    vec2 daz = normalize(vec2(dir.x, dir.z) + vec2(1e-4, 0.0));
    float az = max(dot(saz, daz), 0.0);
    float band = exp(-max(dir.y, 0.0) * 5.5);
    // Eternal: the pale horizon turns gold towards the sun before the band is added.
    float gold_w = clamp(k, 0.0, 1.0) * (0.35 + 0.65 * pow(az, 2.0)) * exp(-up * 1.9) * (1.0 - 0.8 * time_rain.y);
    col = mix(col, vec3(1.0, 0.60, 0.27) * max(luma(col), 0.30) * 1.55, gold_w * 0.72);
    col += strength * band * (0.30 + 0.70 * pow(az, 3.0)) * vec3(1.0, 0.52, 0.2) * 1.15;
    float wash = smoothstep(0.02, 0.35, dir.y) * (1.0 - smoothstep(0.4, 0.95, dir.y));
    col += strength * wash * pow(az, 2.0) * vec3(0.40, 0.20, 0.22) * 0.22;

    // Weather greys the sky.
    float grey = clamp(time_rain.y * 0.75 + time_rain.z * 0.2, 0.0, 0.9);
    col = mix(col, vec3(luma(col)) * mix(1.0, 0.7, time_rain.z), grey);
    return col;
}

// The glow of the sun or the moon around its disc.
vec3 native_celestial_glow(vec3 dir) {
    float s = max(dot(dir, sun_dir.xyz), 0.0);
    float vis = smoothstep(-0.12, 0.06, sun_dir.w) * (1.0 - 0.7 * time_rain.y);
    vec3 warm = mix(vec3(1.0, 0.86, 0.62), vec3(1.0, 0.45, 0.16), 1.0 - smoothstep(0.05, 0.5, sun_dir.w));
    vec3 g = warm * (pow(s, 6.0) * 0.16 + pow(s, 48.0) * 0.45 + pow(s, 600.0) * 1.2) * vis;
    // Classic's sun is a hard square, so it gets a broader soft halo.
    g += warm * (pow(s, 14.0) * 0.14 + pow(s, 120.0) * 0.55 + pow(s, 1500.0) * 1.6) * vis * (1.0 - style.x);
    float m = max(dot(dir, moon_dir.xyz), 0.0);
    float lit_frac = moon_lit_fraction();
    float mvis = smoothstep(-0.12, 0.06, moon_dir.w) * (1.0 - light_color.w) * (1.0 - time_rain.y)
               * smoothstep(0.0, 0.06, lit_frac) * (0.15 + 0.85 * lit_frac);
    g += vec3(0.45, 0.58, 1.0) * (pow(m, 30.0) * 0.07 + pow(m, 400.0) * 0.25) * mvis;
    // Vivid's moon carries a wider, brighter halo.
    g += vec3(0.50, 0.62, 1.0) * (pow(m, 10.0) * 0.03 + pow(m, 90.0) * 0.16 + pow(m, 1200.0) * 0.5) * mvis * style.x;
    return g;
}

// The position on a celestial body's face, in units of its half size.
vec2 body_uv(vec3 dir, vec3 axis, float half_size) {
    vec3 p = dir / dot(dir, axis) - axis;
    vec3 across = vec3(0.0, 0.0, 1.0);
    vec3 along = cross(across, axis);
    return vec2(dot(p, across), dot(p, along)) / half_size;
}

float body_mask(vec2 uv, float round_style) {
    float square = 1.0 - smoothstep(0.88, 1.0, max(abs(uv.x), abs(uv.y)));
    float disc = 1.0 - smoothstep(0.86, 1.0, length(uv));
    return mix(square, disc, round_style);
}

vec3 native_sun_moon(vec3 dir) {
    vec3 col = vec3(0.0);
    float round_style = style.x;
    if (sun_dir.w > -0.16 && dot(dir, sun_dir.xyz) > 0.0) {
        vec2 uv = body_uv(dir, sun_dir.xyz, 0.115);
        float m = body_mask(uv, round_style);
        vec3 warm = mix(vec3(1.0, 0.93, 0.75), vec3(1.0, 0.55, 0.22), 1.0 - smoothstep(0.03, 0.4, sun_dir.w));
        float limb = 1.0 - 0.18 * dot(uv, uv);
        col += warm * 14.0 * m * limb * (1.0 - 0.6 * time_rain.y);
    }
    if (moon_dir.w > -0.16 && dot(dir, moon_dir.xyz) > 0.0) {
        vec2 uv = body_uv(dir, moon_dir.xyz, 0.085);
        float m = body_mask(uv, round_style);
        float crater = vnoise2(uv * 4.5 + 3.1) * 0.6 + vnoise2(uv * 11.0) * 0.4;
        vec3 tint = vec3(0.86, 0.92, 1.0) * (0.55 + 0.7 * smoothstep(0.25, 0.8, crater));
        // The phase: the face is a ball lit from one side; the unlit part
        // keeps a hint of earthshine, and a new moon has no disc at all.
        // Classic's square moon is blocky, so its terminator is too.
        float a = moon_phase_angle();
        float frac = moon_lit_fraction();
        vec2 q = round_style > 0.5 ? uv : (floor(uv * 4.0) + 0.5) * 0.25;
        q /= max(length(q), 1.0);
        float nz = sqrt(max(1.0 - dot(q, q), 0.0));
        // The lit side is the one the moon is travelling towards when it
        // waxes, as in the sky: the terminator runs across its path.
        float facing = dot(vec3(-q.y, q.x, nz), vec3(sin(a), 0.0, cos(a)));
        float lit = round_style > 0.5 ? smoothstep(-0.02, 0.07, facing) : step(0.0, facing - 0.02);
        float earth = 0.05 * smoothstep(0.02, 0.3, frac);
        col += tint * 3.4 * m * mix(earth, 1.0, lit) * smoothstep(0.0, 0.04, frac) * (1.0 - time_rain.y);
    }
    return col;
}

// Stars over the whole night sky, turning with the celestial sphere.
vec3 native_stars(vec3 dir) {
    float night = 1.0 - smoothstep(-0.20, 0.02, sun_dir.w);
    float vis = night * smoothstep(0.0, 0.18, dir.y) * (1.0 - time_rain.y);
    if (vis <= 0.0) return vec3(0.0);
    float c = sun_dir.y;
    float s = -sun_dir.x;
    vec3 p = vec3(c * dir.x + s * dir.y, -s * dir.x + c * dir.y, dir.z) * 110.0;
    ivec3 cell = ivec3(floor(p));
    vec3 h = hash3v(cell);
    if (h.x < 0.90) return vec3(0.0);
    vec3 centre = vec3(cell) + 0.25 + 0.5 * hash3v(cell + ivec3(31, 7, 19));
    float d = length(p - centre);
    float size = 0.10 + 0.14 * h.y;
    float bright = (1.0 - smoothstep(0.0, size, d));
    float twinkle = 0.8 + 0.2 * sin(time_rain.x * (1.5 + 3.0 * h.z) + h.y * 40.0);
    vec3 tint = mix(vec3(0.75, 0.85, 1.0), vec3(1.0, 0.88, 0.7), h.z);
    return tint * bright * twinkle * (1.2 + 3.0 * h.y * h.y) * vis;
}

// Everything but the clouds.
vec3 native_sky_clear(vec3 dir) {
    return native_sky_base(dir) + native_celestial_glow(dir) + native_sun_moon(dir) + native_stars(dir);
}

// The colour the terrain fades into: the sky at the horizon below this
// direction, with the sun's glow, so fog and sky meet without a seam.
vec3 native_fog_color(vec3 dir) {
    vec3 d = normalize(vec3(dir.x, max(dir.y, 0.0), dir.z) + vec3(0.0, 0.01, 0.0));
    return native_sky_base(d) + native_celestial_glow(d) * 0.6;
}

// ---- the Nether and the End -------------------------------------------------

// The Nether's haze colour: the biome's own fog colour (crimson red, warped
// teal-violet, soul sand blue-green, basalt grey, wastes brick red), lifted
// out of vanilla's near black and warmed, since there is no sky to fade into.
vec3 native_nether_haze() {
    // Work in display values: lift the dark biome colour until its strongest
    // channel is about 0.58, keeping its hue, then add a warm floor.
    vec3 d = pow(max(sky_horizon.rgb, vec3(0.0)), vec3(1.0 / 2.2));
    float gain = clamp(0.58 / max(max(d.r, max(d.g, d.b)), 0.04), 1.0, 4.2);
    // the warm floor only where the hue is already warm, so warped stays violet
    float warm = clamp((d.r - d.b) * 4.0 + 0.35, 0.0, 1.0);
    d.g = mix(d.g, d.r * 0.50, 0.30 * warm); // Eternal: wastes and basalt lean orange-brown, not brick red
    d = d * gain + vec3(0.085, 0.034, 0.011) * warm * (1.0 - clamp(gain - 1.0, 0.0, 1.0) * 0.5);
    return pow(clamp(d, 0.0, 1.0), vec3(2.2)) * 0.62;
}

// How much haze covers something `dist` blocks away: dense and close, as a
// cavern's is, reaching almost full at the render distance.
float native_nether_fog(float dist) {
    float rd = max(fog_color.w, 96.0);
    float d = dist / (rd * 0.75);
    return min(1.0 - exp(-pow(d, 1.5)), 0.92);
}

// The End's sky: a dark purple-black dome, a few nebula veils in violet and
// teal, and a scatter of fixed stars.
vec3 native_end_sky(vec3 dir) {
    float up = dir.y;
    // Eternal: a violet dome, lighter and pinker at the horizon, with soft
    // wavering bands of nebula.
    vec3 col = mix(vec3(0.200, 0.085, 0.400), vec3(0.024, 0.011, 0.080), smoothstep(-0.10, 0.60, up));
    vec3 p = dir * 2.3 + vec3(0.0, time_rain.x * 0.002, 0.0);
    float n1 = vnoise3(p * 1.3 + 4.0);
    float n2 = vnoise3(p * 2.9 + 11.0);
    float wob = (n1 - 0.5) * 0.55 + (n2 - 0.5) * 0.22;
    float ph = (up + wob) * 5.5;
    float bands = 0.5 + 0.5 * sin(ph);
    bands = smoothstep(0.15, 0.85, bands);
    float lowband = exp(-max(up + wob * 0.6, 0.0) * 2.2);
    col *= 0.80 + 0.40 * bands;
    col += lowband * vec3(0.17, 0.06, 0.26) * (0.45 + 0.55 * bands);
    float veil = smoothstep(0.5, 0.9, n1 * 0.7 + n2 * 0.4);
    col += veil * vec3(0.040, 0.014, 0.090) + veil * vec3(0.004, 0.016, 0.030) * (1.0 - lowband);
    // Stars: a grid of cells on the sphere, one in about twelve holds one.
    vec3 sp = dir * 95.0;
    ivec3 cell = ivec3(floor(sp));
    vec3 h = hash3v(cell);
    if (h.x > 0.915) {
        vec3 centre = vec3(cell) + 0.25 + 0.5 * hash3v(cell + ivec3(31, 7, 19));
        float d = length(sp - centre);
        float size = 0.10 + 0.14 * h.y;
        float tw = 0.75 + 0.25 * sin(time_rain.x * (1.0 + 2.5 * h.z) + h.y * 40.0);
        vec3 tint = mix(vec3(0.80, 0.70, 1.0), vec3(0.65, 0.95, 1.0), h.z);
        col += tint * (1.0 - smoothstep(0.0, size, d)) * tw * (0.8 + 2.4 * h.y * h.y);
    }
    // Dark gradients band in 8 bits: dither them in linear light.
    col += (ign(gl_FragCoord.xy) - 0.5) * 0.0010;
    return max(col, vec3(0.0));
}

// What a ray that hits no terrain sees in the Nether (haze) or the End.
vec3 native_dim_sky(vec3 dir) {
    return world.x < 1.5 ? native_nether_haze() * mix(1.0, 0.78, smoothstep(0.0, 0.8, dir.y)) : native_end_sky(dir);
}

// The colour terrain fades into, by dimension.
vec3 native_dim_fog_color(vec3 dir) {
    if (world.x < 1.5) return native_nether_haze();
    vec3 d = normalize(vec3(dir.x, max(dir.y, 0.0), dir.z) + vec3(0.0, 0.01, 0.0));
    return mix(vec3(0.200, 0.085, 0.400), vec3(0.110, 0.050, 0.260), smoothstep(0.0, 0.5, d.y)); // Eternal: the violet haze
}

float native_dim_fog(float dist) {
    if (world.x < 1.5) return native_nether_fog(dist);
    float rd = max(fog_color.w, 96.0);
    return min(1.0 - exp(-pow(dist / (rd * 0.95), 1.5)), 0.95);
}

// ---- clouds ------------------------------------------------------------

vec3 world_eye() {
    return vec3(camera_block.xyz) + camera_pos.xyz;
}

vec2 cloud_wind() {
    return vec2(time_rain.x * sky.y, time_rain.x * sky.y * 0.35);
}

float cloud_threshold() {
    return 0.50 - sky.x - 0.14 * time_rain.y - 0.05 * time_rain.z;
}

// Sunlight on cloud tops grows warmer and stronger as the sun gets low, and
// the clouds' own sky light dims at night so they don't outshine the stars.
vec3 cloud_sun_light() {
    return light_color.rgb * 0.5 * (1.0 + 0.7 * (1.0 - smoothstep(0.05, 0.35, sun_dir.w)));
}
vec3 cloud_ambient(float h) {
    float night = mix(0.06, 1.0, light_color.w);
    return (ambient.rgb * (1.15 + 0.5 * h) + vec3(0.004)) * night;
}

float hg(float c, float g) {
    float d = 1.0 + g * g - 2.0 * g * c;
    return (1.0 - g * g) / (4.0 * PI * d * sqrt(d));
}

// ---- Classic's blocky clouds -------------------------------------------
// Vanilla-shaped: a grid of 12-block cells, each filled or empty, extruded
// into slabs `cloud.w` thick at `cloud.z`. Which cells are filled comes from
// a low-frequency value noise (vanilla reads a texture; this is ours). The
// view ray walks the grid cell by cell and shades the first filled box face
// it meets: lit tops, dim undersides, bevelled edges, a fade into the haze.

const float CLOUD_CELL = 24.0; // Classic draws the vanilla map at twice the scale

bool cloud_filled(ivec2 c) {
    if (grid.x > 0.5) {
        // The vanilla map (clouds.png), repeating.
        ivec2 sz = ivec2(grid.xy);
        ivec2 w = ivec2(((c.x % sz.x) + sz.x) % sz.x, ((c.y % sz.y) + sz.y) % sz.y);
        uint i = uint(w.x + w.y * sz.x);
        uint word = cloud_bits[i >> 7u][(i >> 5u) & 3u];
        return ((word >> (i & 31u)) & 1u) != 0u;
    }
    vec2 p = vec2(c);
    float n = 0.58 * vnoise2(p * 0.13 + 3.1) + 0.30 * vnoise2(p * 0.34 + 11.7)
            + 0.12 * hash2(c);
    return n > 0.575 - sky.x * 2.0 - 0.10 * time_rain.y - 0.04 * time_rain.z;
}

// Inside distance (blocks) from point `f` (0..CLOUD_CELL in the cell) to the
// nearest open side or open corner of the filled union: the cell mask `m`
// has one bit per neighbour (bit 0 west, 1 east, 2 north, 3 south, 4..7
// the four diagonals) set when that neighbour is filled.
float cloud_inside(vec2 f, int m) {
    float big = 1e3;
    float dx0 = (m & 1) != 0 ? big : f.x;
    float dx1 = (m & 2) != 0 ? big : CLOUD_CELL - f.x;
    float dz0 = (m & 4) != 0 ? big : f.y;
    float dz1 = (m & 8) != 0 ? big : CLOUD_CELL - f.y;
    float d = min(min(dx0, dx1), min(dz0, dz1));
    // A diagonal hole with both side neighbours filled leaves a concave corner.
    if ((m & 16) == 0 && (m & 5) == 5) d = min(d, length(f));
    if ((m & 32) == 0 && (m & 6) == 6) d = min(d, length(vec2(CLOUD_CELL - f.x, f.y)));
    if ((m & 64) == 0 && (m & 9) == 9) d = min(d, length(vec2(f.x, CLOUD_CELL - f.y)));
    if ((m & 128) == 0 && (m & 10) == 10) d = min(d, length(CLOUD_CELL - f));
    return d;
}

int cloud_mask(ivec2 c) {
    int m = 0;
    if (cloud_filled(c + ivec2(-1, 0))) m |= 1;
    if (cloud_filled(c + ivec2(1, 0))) m |= 2;
    if (cloud_filled(c + ivec2(0, -1))) m |= 4;
    if (cloud_filled(c + ivec2(0, 1))) m |= 8;
    if (cloud_filled(c + ivec2(-1, -1))) m |= 16;
    if (cloud_filled(c + ivec2(1, -1))) m |= 32;
    if (cloud_filled(c + ivec2(-1, 1))) m |= 64;
    if (cloud_filled(c + ivec2(1, 1))) m |= 128;
    return m;
}

// Classic's clouds: the vanilla footprint as rounded, opaque slabs. The view
// ray walks the cell grid; inside each filled cell a short march accumulates
// density from a rounded-box distance (soft falloff at the sides, corners
// and the top and bottom faces), lit white on top with a grey-blue base and
// a bright rim where the sun is behind.
vec4 native_clouds_blocky(vec3 dir, vec3 eye, float tmax) {
    float yb = cloud.z;
    float yt = yb + cloud.w;
    if (abs(dir.y) < 0.004) return vec4(0.0);
    float ta = (yb - eye.y) / dir.y;
    float tb = (yt - eye.y) / dir.y;
    float t_out = max(ta, tb);
    if (t_out <= 0.0) return vec4(0.0);
    float t = max(min(ta, tb), 0.0);
    const float T_MAX = 3000.0;
    // Eternal: stop at the terrain this pixel shows (`tmax`), so blocks
    // nearer than the clouds stay in front of them.
    float t_end = min(T_MAX, tmax);
    if (t >= t_end) return vec4(0.0);
    t_out = min(t_out, t_end);
    // Vanilla scrolls the map 0.6 blocks a second towards -X, 3.96 off in Z.
    vec2 wind = grid.x > 0.5 ? vec2(time_rain.x * 0.6, 3.96) : cloud_wind();
    vec2 o = (eye.xz + wind) / CLOUD_CELL;
    vec2 d = dir.xz / CLOUD_CELL;
    vec2 s = o + d * t;
    ivec2 cell = ivec2(floor(s));
    ivec2 stp = ivec2(d.x >= 0.0 ? 1 : -1, d.y >= 0.0 ? 1 : -1);
    vec2 inv = vec2(abs(d.x) > 1e-7 ? 1.0 / d.x : 1e7, abs(d.y) > 1e-7 ? 1.0 / d.y : 1e7);
    vec2 edge = vec2(stp.x > 0 ? float(cell.x + 1) : float(cell.x),
                     stp.y > 0 ? float(cell.y + 1) : float(cell.y));
    vec2 tn = t + (edge - s) * inv;
    vec2 td = abs(inv);

    float th = cloud.w;
    float R = min(3.6, th * 0.5);
    int sub = clamp(int(cloud.y) / 3, 3, 8);
    vec3 sunl = cloud_sun_light() * mix(1.0, 0.55, time_rain.y);
    float sy = max(sun_dir.y, 0.0);
    float cs = dot(dir, sun_dir.xyz);
    float phase = 0.55 + 1.6 * hg(cs, 0.62) + 0.5 * hg(cs, -0.25);
    vec3 under = cloud_ambient(0.0) * vec3(0.74, 0.86, 1.15) * mix(0.38, 0.20, smoothstep(0.25, 0.6, sun_dir.w));
    vec3 topamb = cloud_ambient(1.0);
    float T = 1.0;
    vec3 acc = vec3(0.0);
    float t_first = -1.0;
    for (int i = 0; i < 40; i++) {
        if (t >= t_out) break;
        float t1 = min(min(tn.x, tn.y), t_out);
        if (cloud_filled(cell)) {
            int m = cloud_mask(cell);
            float len = t1 - t;
            float dt = len / float(sub);
            for (int k = 0; k < sub; k++) {
                float tt = t + (float(k) + 0.5) * dt;
                vec3 p = eye + dir * tt;
                vec2 f = clamp((o + d * tt - vec2(cell)) * CLOUD_CELL, 0.0, CLOUD_CELL);
                float dxz = cloud_inside(f, m);
                float h = clamp((p.y - yb) / th, 0.0, 1.0);
                float dy = min(p.y - yb, yt - p.y);
                vec2 q = max(vec2(R - dxz, R - dy), 0.0);
                float dens = 1.0 - smoothstep(0.0, R, length(q));
                if (dens <= 0.002) continue;
                if (t_first < 0.0) t_first = tt;
                // Sun reaching this spot: shallow towards the top, less deep in.
                float tr = exp(-0.22 * (yt - p.y) / max(sy, 0.25)) * mix(0.55, 1.0, smoothstep(0.0, R, dxz));
                float rim = (1.0 - smoothstep(0.0, R * 1.2, dxz)) * phase;
                vec3 amb = mix(under, topamb, smoothstep(0.0, 1.0, h));
                vec3 lit = amb * (1.0 + 0.6 * h * h)
                         + sunl * (0.25 + 1.4 * h) * (tr * (0.55 + 0.45 * h) + mix(vec3(0.5), vec3(1.7, 0.95, 0.45), 1.0 - smoothstep(0.05, 0.4, sun_dir.w)) * rim * (1.0 - 0.4 * h));
                float a = 1.0 - exp(-dens * dt * 2.2);
                acc += T * a * lit;
                T *= 1.0 - a;
            }
            if (T < 0.03) break;
        }
        if (tn.x < tn.y) { t = tn.x; tn.x += td.x; cell.x += stp.x; }
        else { t = tn.y; tn.y += td.y; cell.y += stp.y; }
    }
    float a = 1.0 - T;
    if (a <= 0.001) return vec4(0.0);
    vec3 col = acc / a;
    // Fade into the horizon haze with distance.
    float tf = max(t_first, 0.0);
    float hz = 1.0 - exp(-tf * 0.00085);
    vec3 hcol = native_fog_color(normalize(vec3(dir.x, 0.0, dir.z) + vec3(0.0, 0.02, 0.0)));
    col = mix(col, hcol, hz * 0.55);
    a *= 1.0 - smoothstep(1100.0, 2900.0, tf);
    return vec4(col * a, a);
}

// The density of the volumetric slab at `p`, 0 to 1, and the height in it.
float slab_density(vec3 p, float yb, float th, float thr, vec2 wind, bool detail) {
    float h = (p.y - yb) / th;
    float prof = smoothstep(0.0, 0.18, h) * (1.0 - smoothstep(0.5, 1.0, h));
    if (prof <= 0.0) return 0.0;
    float cov = fbm2((p.xz + wind) * 0.0042);
    float d = clamp((cov - thr) / 0.30, 0.0, 1.0) * prof;
    if (detail && d > 0.0) {
        float e = vnoise3(vec3(p.x + wind.x, p.y * 1.7, p.z + wind.y) * 0.05);
        d = max(d - (1.0 - e) * 0.55 * (1.0 - 0.6 * d), 0.0);
    }
    return d;
}

// Volumetric clouds: a short march through one slab, one light tap towards
// the sun per sample, a forward-scattering phase and the powder darkening.
vec4 native_clouds_volume(vec3 dir, vec3 eye) {
    float yb = cloud.z;
    float th = cloud.w;
    float top = yb + th;
    float dy = dir.y;
    if (abs(dy) < 0.004) return vec4(0.0);
    float t0 = (yb - eye.y) / dy;
    float t1 = (top - eye.y) / dy;
    float tn = max(min(t0, t1), 0.0);
    float tf = max(t0, t1);
    if (tf <= tn || dy < 0.0 && eye.y < yb) return vec4(0.0);
    tf = min(tf, tn + 1800.0);
    if (tn > 9000.0) return vec4(0.0);
    int steps = int(cloud.y);
    float dt = (tf - tn) / float(steps);
    float t = tn + dt * ign(gl_FragCoord.xy);
    float thr = cloud_threshold();
    vec2 wind = cloud_wind();
    vec3 sunl = cloud_sun_light();
    vec3 sdir = sun_dir.xyz;
    float cosv = dot(dir, sdir);
    float phase = 0.72 + 0.5 * (4.0 * PI * hg(cosv, 0.55)) * 0.32;
    float sigma = 0.085;
    vec3 col = vec3(0.0);
    float trans = 1.0;
    for (int i = 0; i < steps; i++) {
        vec3 p = eye + dir * t;
        float d = slab_density(p, yb, th, thr, wind, true);
        if (d > 0.01) {
            vec3 lp = p + sdir * (th * 0.55);
            float dl = slab_density(lp, yb, th, thr, wind, false);
            float dl2 = slab_density(p + sdir * (th * 1.5), yb, th, thr, wind, false);
            float tau = (dl * 0.55 + dl2 * 1.0) * th * sigma;
            float h = (p.y - yb) / th;
            float powder = 1.0 - 0.55 * exp(-d * 5.0);
            vec3 s = sunl * (exp(-tau) * 0.8 + exp(-tau * 0.25) * 0.2) * phase * powder
                   + cloud_ambient(h) * mix(0.30, 1.0, h);
            float step_t = exp(-d * sigma * dt);
            col += trans * s * (1.0 - step_t);
            trans *= step_t;
            if (trans < 0.03) break;
        }
        t += dt;
    }
    float fade = exp(-tn * 0.00030);
    float a = (1.0 - trans) * fade;
    return vec4(col * fade, a);
}


// ---- the grade -----------------------------------------------------------
// Exposure, saturation and a contrasty filmic curve (an ACES-like fit), then
// back to display gamma with a hair of dither against banding in the sky.
vec3 look_tonemap(vec3 c, vec2 frag) {
    c *= style.y * 0.88;
    // Eternal: very bright emissives (lava, fire, magma) roll off towards a hot
    // cream-white, keeping a little of their hue, instead of staying orange.
    float peak = max(c.r, max(c.g, c.b));
    float hot = smoothstep(1.8, 6.0, peak);
    c = mix(c, vec3(peak) * mix(vec3(1.0), c / max(peak, 1e-4), 0.55), hot * 0.6);
    float l = luma(c);
    // Vibrance: strongly coloured surfaces (concrete, wool, ores) gain a
    // little more than already-muted ones (grass, stone).
    float vib = 1.0 + 0.30 * smoothstep(0.55, 1.0, saturation_of(c));
    c = mix(vec3(l), c, mix(0.95, 1.02, style.x) * style.z * vib);
    c = max(c, vec3(0.0));
    vec3 t = (c * (2.51 * c + 0.03)) / (c * (2.43 * c + 0.59) + 0.14);
    t = clamp(t, 0.0, 1.0);
    t = pow(t, vec3(1.0 / 2.2));
    return clamp(t + (ign(frag) - 0.5) * (1.5 / 255.0), 0.0, 1.0);
}

vec3 native_sky(vec3 dir) {
    vec3 col = native_sky_clear(dir);
    if (cloud.x > 0.5) {
        vec3 eye = world_eye();
        vec4 c = cloud.x > 1.5 ? native_clouds_volume(dir, eye) : native_clouds_blocky(dir, eye, 1e9);
        col = col * (1.0 - c.a) + c.rgb;
    }
    return col;
}

// Eternal: Classic's clouds in front of terrain `dist` blocks away (seen from
// above the slab or across the horizon); blend over an already hazed colour.
vec3 native_clouds_over_terrain(vec3 col, vec3 dir, float dist) {
    if (cloud.x < 0.5 || cloud.x > 1.5) return col;
    vec4 c = native_clouds_blocky(dir, world_eye(), dist);
    return col * (1.0 - c.a) + c.rgb;
}

#endif

