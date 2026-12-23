uniform sampler2D g_Texture0; // {"hidden":true}
uniform vec3 g_Tint; // {"material":"tint","type":"color","default":"1 1 1"}
uniform float g_Exposure; // {"material":"exposure","default":1,"range":[0,64]}
uniform float g_Saturation; // {"material":"saturation","default":1,"range":[0,2]}
uniform float g_Warmth; // {"material":"warmth","default":0,"range":[0,1]}
uniform float g_Ceiling; // {"material":"ceiling","default":2,"range":[0,2]}
uniform float g_Desaturate; // {"material":"desaturate","default":0,"range":[0,1]}
varying vec2 v_TexCoord;

void main() {
    vec4 source = texSample2D(g_Texture0, v_TexCoord);
    vec3 rgb = source.rgb * g_Tint * g_Exposure;
    vec3 lumaWeights = vec3(0.2126, 0.7152, 0.0722);
    float highlight = smoothstep(0.18, 0.85, dot(rgb, lumaWeights));
    rgb *= mix(vec3(1.0), vec3(1.12, 1.02, 0.76), g_Warmth * highlight);
    float luma = dot(rgb, lumaWeights);
    rgb = max(vec3(0.0), mix(vec3(luma), rgb,
        g_Saturation * (1.0 + 0.12 * g_Warmth) * (1.0 - g_Desaturate)));
    if (g_Ceiling <= 1.0) {
        float peak = max(rgb.r, max(rgb.g, rgb.b));
        rgb *= min(1.0, g_Ceiling / max(peak, 0.00001));
    }
    gl_FragColor = vec4(rgb, source.a);
}
