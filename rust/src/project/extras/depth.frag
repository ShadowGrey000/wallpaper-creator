uniform sampler2D g_Texture0; // {"hidden":true}
uniform sampler2D g_Texture1; // {"hidden":true}
uniform float g_DepthStrength; // {"material":"strength","label":"Depth strength","default":0.5,"range":[0,1.5]}
uniform vec2 g_ParallaxPosition;
varying vec2 v_TexCoord;

void main() {
	// A little zoom makes room, so the edges of the picture stay hidden.
	vec2 spot = (v_TexCoord - vec2(0.5, 0.5)) / (1.0 + g_DepthStrength * 0.05) + vec2(0.5, 0.5);
	vec2 push = (g_ParallaxPosition - vec2(0.5, 0.5)) * vec2(1.0, -1.0) * g_DepthStrength * 0.045;

	// Look from near to far for the first part of the picture that covers this spot.
	float level = 1.0;
	float gap = 0.0;
	float found = 0.0;
	for (int i = 0; i < 24; i++) {
		if (found < 0.5) {
			float here = 1.0 - float(i) / 23.0;
			float depth = texSample2DLod(g_Texture1, spot - push * (here - 0.5), 0.0).r;
			if (depth >= here) {
				// Blend between the last two steps to avoid visible layers.
				float over = depth - here;
				level = here + over / max(over + gap, 0.0001) / 23.0;
				found = 1.0;
			} else {
				gap = here - depth;
				level = here;
			}
		}
	}
	gl_FragColor = texSample2D(g_Texture0, spot - push * (level - 0.5));
}
