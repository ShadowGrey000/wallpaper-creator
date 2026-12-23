// [COMBO] {"combo":"EFFECT","default":0}

varying vec2 v_TexCoord;
varying vec4 v_Color;

void main() {
    vec2 p = v_TexCoord * 2.0 - 1.0;
    float coverage;
    vec3 tint = v_Color.rgb;
#if EFFECT == 0
    float r = length(p);
    coverage = (1.0 - smoothstep(0.06, 0.26, r)) * 0.70
        + (1.0 - smoothstep(0.0, 1.0, r)) * 0.30;
#elif EFFECT == 1
    coverage = 1.0 - smoothstep(0.10, 1.0, length(p));
#elif EFFECT == 2
    // Pointed blade with an asymmetrical central vein and fine side veins.
    float blade = max(0.0, 0.85 * (1.0 - abs(p.y)) * (1.0 + 0.22 * p.y));
    float side = abs(p.x - 0.10 * (1.0 - p.y * p.y));
    coverage = (1.0 - smoothstep(blade - 0.09, blade, side))
        * (1.0 - smoothstep(0.86, 1.0, abs(p.y)));
    float vein = 1.0 - smoothstep(0.02, 0.07, side);
    float ribs = pow(0.5 + 0.5 * cos((p.y - side * 0.65) * 25.0), 9.0);
    tint *= 0.73 + 0.24 * vein + 0.13 * ribs;
#elif EFFECT == 3
    // Rounded petal with a shallow notch and a narrower base.
    float blade = length(vec2(p.x / (0.77 + p.y * 0.21), p.y * 0.98));
    float notch = 1.0 - smoothstep(0.0, 0.25, length(vec2(p.x, p.y - 1.12)));
    coverage = (1.0 - smoothstep(0.82, 1.0, blade)) * (1.0 - notch);
    tint *= 0.74 + 0.26 * smoothstep(-1.0, 0.8, p.y);
#elif EFFECT == 4
    float along = v_TexCoord.y;
    float across = v_TexCoord.x / max(0.025, along);
    float fan = 1.0 - smoothstep(0.10, 1.0, abs(across));
    float shafts = 0.55 + 0.45 * cos(across * 15.0 + 0.5 * sin(across * 9.0));
    coverage = fan * shafts * smoothstep(0.0, 0.11, along) * (1.0 - smoothstep(0.15, 1.05, along));
#else
    coverage = 0.72 + 0.28 * v_TexCoord.y;
#endif
    gl_FragColor = vec4(tint, v_Color.a * coverage);
}
