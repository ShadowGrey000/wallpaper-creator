uniform sampler2D g_Texture0; // {"hidden":true}
uniform vec4 g_Texture0Resolution;
uniform float g_FlareIntensity; // {"material":"intensity","label":"Lens flare intensity","default":0.55,"range":[0,1]}
uniform vec2 g_FlareSource; // {"material":"source","label":"Light source","default":"0.68 0.28"}
uniform float g_FlareHaloSize; // {"material":"halosize","label":"Halo size","default":0.26,"range":[0.05,0.8]}
uniform float g_FlareGhostCount; // {"material":"ghostcount","label":"Ghost count","default":4,"range":[0,8]}
uniform vec3 g_FlareTint; // {"material":"tint","label":"Flare tint","type":"color","default":"1 0.88 0.72"}
uniform float g_FlareFalloff; // {"material":"falloff","label":"Falloff","default":2,"range":[0.5,4]}
varying vec2 v_TexCoord;

void main() {
	vec4 source = texSample2D(g_Texture0, v_TexCoord);
	float intensity = clamp(g_FlareIntensity, 0.0, 1.0);
	if (intensity <= 0.0001) {
		gl_FragColor = source;
		return;
	}

	// Smoothly fade light sources moved outside the frame so no edge streaks remain.
	vec2 outside = max(max(-g_FlareSource, g_FlareSource - vec2(1.0, 1.0)), vec2(0.0, 0.0));
	float offscreenDist = length(outside);
	float visibility = 1.0 - smoothstep(0.0, 0.35, offscreenDist);
	if (visibility <= 0.0001) {
		gl_FragColor = source;
		return;
	}

	float aspect = max(g_Texture0Resolution.x, 1.0) / max(g_Texture0Resolution.y, 1.0);
	float haloSize = max(0.03, g_FlareHaloSize);
	float falloff = max(0.4, g_FlareFalloff);

	vec2 toSource = (v_TexCoord - g_FlareSource) * vec2(aspect, 1.0);
	float distSource = length(toSource);
	float halo = pow(clamp(1.0 - distSource / haloSize, 0.0, 1.0), falloff);
	float core = pow(clamp(1.0 - distSource / (haloSize * 0.28), 0.0, 1.0), falloff + 1.0) * 0.85;

	vec3 accum = g_FlareTint * (halo * 0.55 + core * 0.65);

	// Optical ghosts along the axis from the source through the frame center.
	vec2 opposite = vec2(1.0, 1.0) - g_FlareSource;
	float ghostCount = clamp(g_FlareGhostCount, 0.0, 8.0);
	for (int i = 1; i <= 8; i++) {
		float idx = float(i);
		if (idx <= ghostCount + 0.5) {
			float t = (idx + 0.35) / (ghostCount + 1.2);
			vec2 ghostPos = mix(g_FlareSource, opposite, t * 1.15);
			vec2 gd = (v_TexCoord - ghostPos) * vec2(aspect, 1.0);
			float gRadius = haloSize * (0.14 + 0.09 * (idx - 2.0 * floor(idx * 0.5)));
			float gDist = length(gd) / max(gRadius, 0.02);
			float disc = pow(clamp(1.0 - gDist, 0.0, 1.0), max(1.0, falloff * 0.85));
			float ring = exp(-pow((gDist - 0.78) * 5.0, 2.0)) * 0.35;
			vec3 chroma = vec3(
				0.9 + 0.1 * sin(idx * 1.3),
				0.9 + 0.1 * sin(idx * 1.3 + 2.094),
				0.9 + 0.1 * sin(idx * 1.3 + 4.188)
			);
			accum += g_FlareTint * chroma * (disc * 0.22 + ring * 0.18);
		}
	}

	// Soft edge taper prevents frame-border streaks when source is near an edge.
	float edgePad = min(min(v_TexCoord.x, 1.0 - v_TexCoord.x), min(v_TexCoord.y, 1.0 - v_TexCoord.y));
	float edgeMask = smoothstep(0.0, 0.025, edgePad);

	// Cap brightness before text compositing so widgets remain legible.
	vec3 flare = min(accum * intensity * visibility * edgeMask, vec3(0.85, 0.85, 0.85));
	vec3 blended = 1.0 - (1.0 - clamp(source.rgb, 0.0, 1.0)) * (1.0 - flare);
	gl_FragColor = vec4(min(blended, vec3(0.96, 0.96, 0.96)), source.a);
}
