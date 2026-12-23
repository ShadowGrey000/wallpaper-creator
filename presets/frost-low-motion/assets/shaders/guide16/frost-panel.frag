uniform sampler2D g_Texture0; // {"hidden":true}
uniform vec3 g_Tint; // {"material":"tint","default":"1 1 1"}
uniform vec4 g_View; // {"material":"view","default":"1 1 1 1"}
uniform float g_Blur; // {"material":"blur","default":1,"range":[0,1]}
varying vec2 v_TexCoord;

void main() {
    vec2 uv = v_TexCoord;
    vec2 p = (uv - 0.5) / g_View.xy;
    vec2 box = abs(p) - vec2(0.286, 0.128);
    float mask = 1.0 - smoothstep(0.008, 0.014, length(max(box, vec2(0.0, 0.0))));
    vec3 scene = texSample2D(g_Texture0, uv).rgb;
    if (mask > 0.0) {
        vec3 blurred = scene;
        if (g_Blur > 0.0) {
            vec2 stepUV = 0.006 * g_View.xy / g_View.zw;
            blurred = (4.0 * scene
                + texSample2D(g_Texture0, uv + vec2(stepUV.x, 0.0)).rgb
                + texSample2D(g_Texture0, uv - vec2(stepUV.x, 0.0)).rgb
                + texSample2D(g_Texture0, uv + vec2(0.0, stepUV.y)).rgb
                + texSample2D(g_Texture0, uv - vec2(0.0, stepUV.y)).rgb) / 8.0;
        }
        // A brighter rim keeps the glass readable as a panel on any video.
        float rim = mask * smoothstep(-0.004, 0.006, max(box.x, box.y));
        scene = mix(scene, mix(mix(scene, blurred, g_Blur), g_Tint, 0.74), mask);
        scene = mix(scene, vec3(1.0, 1.0, 1.0), 0.45 * rim);
    }
    gl_FragColor = vec4(scene, 1.0);
}
