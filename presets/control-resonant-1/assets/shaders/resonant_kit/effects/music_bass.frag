uniform sampler2D g_Texture0; // {"hidden":true}
uniform float g_Zoom; // {"material":"zoom","default":0,"range":[0,1]}
uniform float g_Glitch; // {"material":"glitch","default":0,"range":[0,1]}
uniform float g_Brightness; // {"material":"brightness","default":0,"range":[0,1]}
uniform float g_Time;
varying vec2 v_TexCoord;

void main() {
    vec2 uv = (v_TexCoord - 0.5) * (1.0 - 0.04 * g_Zoom) + 0.5;
    float row = floor(uv.y * 28.0);
    float noise = fract(sin(row * 71.47 + floor(g_Time * 12.0)) * 43758.55);
    uv.x = clamp(uv.x + (noise - 0.5) * 0.024 * g_Glitch, 0.0, 1.0);
    vec4 color = texSample2D(g_Texture0, uv);
    gl_FragColor = vec4(color.rgb * (1.0 + 0.10 * g_Brightness), color.a);
}
