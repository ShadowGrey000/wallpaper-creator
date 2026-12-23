uniform sampler2D g_Texture0; // {"hidden":true}
uniform vec4 g_Texture0Resolution;
uniform vec3 g_TextEffectColor; // {"material":"tint","label":"Tint","type":"color","default":"1 1 1"}
uniform vec4 g_TextEffectShape; // {"material":"shape","label":"Blur, outline, offset and opacity","default":"0 0 0 0"}
uniform vec2 g_TextReveal; // {"material":"reveal","label":"Reveal progress and direction","default":"1 0"}
varying vec2 v_TexCoord;

// Sampling this semicircle at both signs of the radius gives eight taps.
vec4 halfRing(vec2 uv, vec2 radius) {
	vec2 horizontal = vec2(radius.x, 0.0);
	vec2 vertical = vec2(0.0, radius.y);
	vec2 diagonal = radius * 0.70710678;
	vec2 opposite = vec2(diagonal.x, -diagonal.y);
	return vec4(
		texSample2D(g_Texture0, uv + horizontal).a,
		texSample2D(g_Texture0, uv + vertical).a,
		texSample2D(g_Texture0, uv + diagonal).a,
		texSample2D(g_Texture0, uv + opposite).a
	);
}

float ringMean(vec2 uv, vec2 radius) {
	return dot(halfRing(uv, radius) + halfRing(uv, -radius), vec4(0.125, 0.125, 0.125, 0.125));
}

vec4 applyTextEffect(vec4 source, vec2 uv) {
	if (source.a >= 1.0 || g_TextEffectShape.w <= 0.0) {
		return source;
	}

	vec2 pixel = 1.0 / max(g_Texture0Resolution.xy, vec2(1.0, 1.0));
	float halo = 0.0;
	if (g_TextEffectShape.x > 0.0) {
		vec2 radius = pixel * g_TextEffectShape.x;
		vec2 center = uv - pixel * g_TextEffectShape.z;
		halo = 0.22 * texSample2D(g_Texture0, center).a;
		halo += 0.40 * ringMean(center, radius * 0.30);
		halo += 0.26 * ringMean(center, radius * 0.60);
		halo += 0.12 * ringMean(center, radius);
		halo = 1.0 - (1.0 - halo) * (1.0 - halo);
	}

	float edge = 0.0;
	if (g_TextEffectShape.y > 0.0) {
		vec2 radius = pixel * g_TextEffectShape.y;
		vec4 coverage = max(halfRing(uv, radius), halfRing(uv, -radius));
		edge = max(max(coverage.x, coverage.y), max(coverage.z, coverage.w));
	}

	float underneath = max(halo, edge) * g_TextEffectShape.w * (1.0 - source.a);
	float opacity = source.a + underneath;
	vec3 color = (source.rgb * source.a + g_TextEffectColor * underneath) / max(opacity, 0.00001);
	return vec4(color, opacity);
}

void main() {
	vec4 result = applyTextEffect(texSample2D(g_Texture0, v_TexCoord), v_TexCoord);
	float progress = clamp(g_TextReveal.x, 0.0, 1.0);
	if (progress < 0.999) {
		float edge = 0.015;
		float mask = g_TextReveal.y > 0.5
			? smoothstep(1.0 - progress - edge, 1.0 - progress + edge, v_TexCoord.x)
			: 1.0 - smoothstep(progress - edge, progress + edge, v_TexCoord.x);
		result.a *= clamp(mask, 0.0, 1.0);
	}
	gl_FragColor = result;
}
