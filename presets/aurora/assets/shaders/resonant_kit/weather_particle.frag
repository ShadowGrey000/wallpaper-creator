// [COMBO] {"combo":"SNOW","default":0}

varying vec2 v_TexCoord;
varying vec4 v_Color;

void main() {
    vec2 p = abs(v_TexCoord * 2.0 - 1.0);
#if SNOW
    float coverage = 1.0 - smoothstep(0.18, 1.0, length(p));
#else
    float coverage = (1.0 - smoothstep(0.12, 1.0, p.x)) *
        smoothstep(0.0, 0.75, v_TexCoord.y) * (1.0 - smoothstep(0.80, 1.0, v_TexCoord.y));
#endif
    gl_FragColor = vec4(v_Color.rgb, v_Color.a * coverage);
}
