// [COMBO] {"combo":"CLICK_PULSE","default":0}
// [COMBO] {"combo":"CURSOR_TRAIL","default":0}
// [COMBO] {"combo":"BURST_PARTICLE","default":0}

uniform sampler2D g_Texture0; // {"hidden":true}
uniform vec4 g_Color4;
#if BURST_PARTICLE
varying vec4 v_Color;
#endif
varying vec2 v_TexCoord;

void main() {
	vec2 offset = abs(v_TexCoord - vec2(0.5, 0.5)) * 2.0;
	float radius = length(offset);

#if CLICK_PULSE
	float edge = abs(radius - 0.81);
	float core = 1.0 - smoothstep(0.012, 0.033, edge);
	float glow = 0.35 * (1.0 - smoothstep(0.025, 0.17, edge));
#elif CURSOR_TRAIL
	float ends = 1.0 - smoothstep(0.72, 1.0, offset.x);
	float core = (1.0 - smoothstep(0.03, 0.35, offset.y)) * ends;
	float glow = 0.45 * (1.0 - smoothstep(0.0, 1.0, offset.y)) * ends;
#elif BURST_PARTICLE
	float core = 1.0 - smoothstep(0.08, 0.42, radius);
	float glow = 0.55 * (1.0 - smoothstep(0.18, 1.0, radius));
#else
	float core = 1.0 - smoothstep(0.04, 0.14, radius);
	float glow = 0.48 * (1.0 - smoothstep(0.07, 0.46, radius));
#endif

#if BURST_PARTICLE
	float alpha = max(core, glow) * v_Color.a;
	gl_FragColor = vec4(v_Color.rgb, alpha);
#else
	float alpha = max(core, glow) * g_Color4.a;
	gl_FragColor = vec4(g_Color4.rgb, alpha);
#endif
}
