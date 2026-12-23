uniform sampler2D g_Texture0; // {"hidden":true}
uniform vec4 g_Color4;
varying vec2 v_TexCoord;

void main() {
	vec2 centered = abs(v_TexCoord - vec2(0.5, 0.5)) * 2.0;
	float edgeX = 1.0 - smoothstep(0.76, 1.0, centered.x);
	float edgeY = 1.0 - smoothstep(0.84, 1.0, centered.y);
	float mask = edgeX * edgeY;
	float core = (1.0 - smoothstep(0.0, 0.6, centered.x)) * (1.0 - smoothstep(0.0, 0.85, centered.y));
	vec3 rgb = g_Color4.rgb * (0.9 + 0.25 * core);
	gl_FragColor = vec4(rgb, mask * g_Color4.a);
}
