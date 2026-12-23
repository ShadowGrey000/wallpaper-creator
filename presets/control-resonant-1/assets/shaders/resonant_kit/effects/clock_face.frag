uniform vec4 g_Dial; // {"material":"dial","default":"0 0 0 0"}
uniform vec4 g_Geometry; // {"material":"geometry","default":"0.08 0.04 0 0"}
uniform vec4 g_Hands; // {"material":"hands","default":"0.50 0.70 0.82 12"}
uniform vec3 g_Face; // {"material":"face","type":"color","default":"0.04 0.07 0.09"}
uniform vec3 g_First; // {"material":"first","type":"color","default":"0.80 0.94 0.98"}
uniform vec3 g_Second; // {"material":"second","type":"color","default":"0.36 0.72 0.85"}
uniform vec3 g_Third; // {"material":"third","type":"color","default":"0.95 0.50 0.28"}
varying vec2 v_TexCoord;
const float TAU = 6.28318530718;

float band(float x, float halfWidth) {
    return 1.0 - smoothstep(max(0.0, halfWidth - 0.008), halfWidth + 0.008, abs(x));
}

float hand(vec2 p, float turns, float extent, float weight) {
    vec2 axis = vec2(sin(turns * TAU), cos(turns * TAU));
    float t = clamp(dot(p, axis), 0.0, extent);
    return band(length(p - axis * t), weight);
}

vec4 ink(vec4 base, vec3 color, float a) {
    float combined = a + base.a * (1.0 - a);
    return vec4((color * a + base.rgb * base.a * (1.0 - a)) / max(combined, 0.0001), combined);
}

vec4 arc(vec4 base, float distance, float angle, float radius, float fraction, vec3 color) {
    float mask = band(distance - radius, g_Geometry.x * 0.5);
    float filled = fraction > 0.0 && angle <= fraction ? 1.0 : 0.0;
    return ink(base, color, mask * mix(0.18, 1.0, filled));
}

void main() {
    vec2 p = vec2(v_TexCoord.x - 0.5, 0.5 - v_TexCoord.y) * 2.0;
    float r = length(p);
    float turn = atan(p.x / max(abs(p.y), 0.00001)) / TAU;
    turn = (p.y < 0.0 ? 0.5 - turn : turn) - g_Geometry.z;
    float angle = turn - floor(turn);
    vec4 result = vec4(0.0, 0.0, 0.0, 0.0);
    if (g_Dial.w < 0.5) {
        result = ink(result, g_Face, (1.0 - smoothstep(0.96, 0.98, r)) * 0.95);
        if (g_Hands.w > 0.0) {
            float tickPosition = angle * g_Hands.w + 0.5;
            float tick = band(tickPosition - floor(tickPosition) - 0.5, g_Hands.w * 0.0025);
            result = ink(result, g_First, tick * band(r - 0.88, 0.06));
        }
        result = ink(result, g_First, hand(p, g_Dial.x, g_Hands.x, 0.035));
        result = ink(result, g_Second, hand(p, g_Dial.y, g_Hands.y, 0.024));
        result = ink(result, g_Third, hand(p, g_Dial.z, g_Hands.z, 0.012));
        result = ink(result, g_First, band(r, 0.043));
    } else if (g_Dial.w < 2.5) {
        float stepSize = g_Geometry.x + g_Geometry.y;
        result = arc(result, r, angle, 0.90, g_Dial.x, g_First);
        result = arc(result, r, angle, 0.90 - stepSize, g_Dial.y, g_Second);
        if (g_Dial.w < 1.5) result = arc(result, r, angle, 0.90 - 2.0 * stepSize, g_Dial.z, g_Third);
    } else {
        float barX = (p.x + 0.90) / 1.80;
        float bounds = step(0.0, barX) * step(barX, 1.0);
        result = ink(result, g_First, band(p.y - 0.37, 0.14) * bounds * (barX <= g_Dial.x ? 1.0 : 0.18));
        result = ink(result, g_Second, band(p.y + 0.37, 0.14) * bounds * (barX <= g_Dial.y ? 1.0 : 0.18));
    }
    gl_FragColor = result;
}
