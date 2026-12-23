uniform sampler2D g_Texture0; // {"hidden":true}
uniform vec4 g_Motion; // {"material":"motion","default":"0 1 0 0"}
varying vec2 v_TexCoord;
void main() {
    vec2 uv = v_TexCoord;
    float fade = 1.0;
    float mode = g_Motion.x;
    float rest = 1.0 - g_Motion.y;
    if (mode == 1.0 && rest > 0.0) {
        uv.y -= rest * 0.28;
        uv.y = (uv.y - 0.5) / (1.0 - 0.45 * rest) + 0.5;
        fade = 1.0 - rest * 0.5;
    }
    if (mode == 2.0) uv.x -= rest * 0.16;
    if (mode == 3.0) fade = 1.0 - rest;
    if (mode == 4.0) {
        float stripe = floor(uv.y * 13.0);
        uv.x += sin(stripe * 23.7 + floor(g_Motion.y * 7.0) * 11.0) * rest * 0.065;
        fade = 1.0 - rest * 0.35;
    }
    vec4 texel = texSample2D(g_Texture0, clamp(uv, 0.0, 1.0));
    texel.a *= fade * step(0.0, uv.x) * step(uv.x, 1.0) * step(0.0, uv.y) * step(uv.y, 1.0);
    gl_FragColor = texel;
}
