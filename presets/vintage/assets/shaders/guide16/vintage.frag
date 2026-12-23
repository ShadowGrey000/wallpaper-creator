#define THEME 11
uniform sampler2D g_Texture0; // {"hidden":true}
uniform vec3 g_Base; // {"material":"base","default":"0 0 0"}
uniform vec3 g_Accent; // {"material":"accent","default":"0 0 0"}
uniform vec3 g_Light; // {"material":"light","default":"1 1 1"}
uniform vec4 g_View; // {"material":"view","default":"1 1 1 1"}
uniform float g_Mix; // {"material":"artmix","default":0.6,"range":[0,1]}
uniform float g_Phase; // {"material":"phase","default":0}
uniform float g_Bass; // {"material":"bass","default":0}
uniform float g_Glitch; // {"material":"glitch","default":0}
uniform float g_Fog; // {"material":"fog","default":0}
uniform float g_Blur; // {"material":"blur","default":0}
uniform float g_Leaves; // {"material":"leaves","default":0}
uniform float g_Scanlines; // {"material":"scanlines","default":0}
uniform vec4 g_Scratch; // {"material":"scratch","default":"0 0 0 0"}
uniform vec4 g_Texture0Resolution;
varying vec2 v_TexCoord;

float fraction(float value) {
    return value - floor(value);
}

float hash(vec2 p) {
    return fraction(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453);
}

float halo(float d, float falloff) {
    return exp(-d * d * falloff);
}

float leaf(vec2 p, float slope) {
    p = vec2(p.x + slope * p.y, p.y);
    return 1.0 - smoothstep(0.82, 1.0, length(p * vec2(20.0, 49.0)));
}

vec3 recipe(vec2 p, vec2 q, vec3 source, vec2 uv) {
    // Tint the video, then draw the accents over it at full strength.
    vec3 col = mix(source, g_Base, g_Mix);
    // p is centered in the visible frame, with positive y toward the top.
    // q uses the shorter axis as a unit so circles remain circular.
#if THEME == 1
    float edge = smoothstep(0.39, 0.49, abs(p.x));
    float scan = hash(vec2(floor(p.y * 97.0), floor(g_Phase * 120.0)));
    float cut = smoothstep(0.89, 0.98, scan);
    float slash = halo(p.x - 0.27 - 0.48 * p.y, 1900.0);
    col = mix(col, g_Accent, slash * 0.45 * smoothstep(0.04, 0.33, p.x));
    col = mix(col, g_Accent, edge * max(g_Glitch * cut, g_Bass));
#elif THEME == 2
    float fog = halo(p.y - 0.09 - 0.07 * sin(p.x * 8.0), 24.0);
    col = mix(col, mix(g_Accent, g_Light, 0.3), fog * g_Fog);
    float city = hash(vec2(floor((p.x + 0.5) * 55.0), 3.0));
    col *= 1.0 - 0.23 * (1.0 - smoothstep(-0.15, -0.142, p.y + city * 0.23));
#elif THEME == 3
    float horizon = -0.12;
    float below = horizon - p.y;
    float glow = halo(below, 620.0) * halo(p.x, 12.0);
    col = mix(col, g_Accent, 0.37 * glow);
    if (below > 0.006) {
        float z = 1.0 / (below + 0.055);
        float spoke = abs(fraction(p.x * z * 8.0 + 0.5) - 0.5);
        float crossbar = abs(fraction(z * 0.80 + 0.5) - 0.5);
        float grid = 1.0 - smoothstep(0.012, 0.057, min(spoke, crossbar));
        col = mix(col, g_Light, grid * 0.26 * smoothstep(0.023, 0.14, below));
    }
#elif THEME == 4
    float radius = length(q);
    float rim = halo(radius - 0.19, 210000.0);
    col = mix(col, g_Accent, 0.14 * halo(radius - 0.18, 110.0) + 0.42 * rim);
#elif THEME == 5
    float x = p.x * 8.0;
    float a = p.y - (0.25 + 0.09 * sin(x + g_Phase * 6.28318530718));
    float b = p.y - (0.31 + 0.08 * cos(x * 0.75 - g_Phase * 6.28318530718));
    float top = smoothstep(0.0, 0.14, p.y);
    col = mix(col, g_Light, top * 0.53 * halo(b, 155.0));
    col = mix(col, g_Accent, top * 0.70 * halo(a, 280.0));
#elif THEME == 6
    float slope = -0.15 + 0.10 * cos(p.x * 8.0) - 0.065 * sin(p.x * 19.0);
    col = mix(col, g_Accent, 0.34 * (1.0 - smoothstep(-0.03, 0.025, p.y - slope)));
    col = mix(col, vec3(1.0, 1.0, 1.0), 0.80 * (1.0 - smoothstep(-0.17, -0.03, p.y - slope)));
#elif THEME == 7
    float warmth = halo(p.y + 0.46, 16.0) * halo(p.x, 5.0);
    col = mix(col, g_Accent, (0.25 + g_Bass) * warmth);
    col = mix(col, g_Light, 0.10 * warmth * warmth);
#elif THEME == 8
    col = mix(col, g_Accent, 0.61 * halo(q.y + q.x * 0.3, 5.0));
    col = mix(col, g_Light, 0.08 * halo(length(p - vec2(-0.39, 0.34)), 21.0));
#elif THEME == 9
    vec2 a = (p - vec2(-0.36, -0.29)) * g_View.zw;
    vec2 b = (p - vec2(0.34, 0.30)) * g_View.zw;
    float leaves = max(max(leaf(a, -0.8), leaf(a + vec2(0.055, 0.045), 1.3)),
                       max(leaf(b, 1.2), leaf(b - vec2(0.045, 0.06), -0.8)));
    col = mix(col, mix(g_Accent, g_Light, 0.6), g_Leaves * leaves * 0.42);
#elif THEME == 10
    float scan = 1.0 - step(1.0, mod(floor(uv.y * g_Texture0Resolution.y), 4.0));
    float grid = 1.0 - step(0.016, min(fraction((p.x + 0.5) * 24.0),
                                     fraction((p.y + 0.5) * 18.0)));
    col = mix(col, g_Accent, 0.055 * grid) * (1.0 - scan * g_Scanlines);
#elif THEME == 11
    float luma = clamp(dot(source, vec3(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
    col = mix(g_Base, g_Accent, smoothstep(0.0, 0.67, luma));
    col = mix(col, g_Light, smoothstep(0.52, 1.0, luma));
    float scratchLine = halo((p.x - g_Scratch.x) * g_View.z, 900000.0);
    float segment = 1.0 - smoothstep(0.11, 0.25, abs(p.y - g_Scratch.y));
    col = mix(col, g_Light, g_Scratch.z * scratchLine * segment);
#endif
    return col;
}

void main() {
    vec2 uv = v_TexCoord;
    vec2 p = (uv - 0.5) / g_View.xy;
    // Fullscreen source UV starts at the top.
    p.y = -p.y;
    vec2 q = p * g_View.zw;
    vec3 source = texSample2D(g_Texture0, uv).rgb;
    vec3 art = recipe(p, q, source, uv);
#if THEME == 11
    float strength = g_Mix;
#else
    // The accents only fade when the tint is almost off, so 0 leaves the plain video.
    float strength = min(1.0, g_Mix * 5.0);
#endif
    gl_FragColor = vec4(mix(source, art, strength), 1.0);
}
