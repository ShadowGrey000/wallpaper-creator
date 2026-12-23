uniform sampler2D g_Texture0; // {"hidden":true}
uniform vec4 g_Texture0Resolution;
uniform float g_FocusMode; // {"material":"mode","label":"Focus mode","default":1,"range":[0,2]}
uniform vec2 g_FocusCenter; // {"material":"center","label":"Focus center","default":"0.5 0.5"}
uniform vec4 g_FocusParams; // {"material":"params","label":"Width, falloff, angle, radius","default":"0.24 0.18 0 10"}
uniform float g_FocusSpotAspect; // {"material":"spotaspect","label":"Spot aspect","default":1,"range":[0.4,2.5]}
varying vec2 v_TexCoord;

#define CREATOR_FOCUS_SAMPLE_CAP 13
#define CREATOR_FOCUS_KERNEL_SCALE 1.0

vec3 sampleClamped(vec2 uv, vec2 halfPixel) {
	return texSample2D(g_Texture0, clamp(uv, halfPixel, vec2(1.0, 1.0) - halfPixel)).rgb;
}

void main() {
	vec4 source = texSample2D(g_Texture0, v_TexCoord);
	float bandWidth = max(0.01, g_FocusParams.x);
	float falloff = max(0.01, g_FocusParams.y);
	float angle = g_FocusParams.z;
	float radiusPx = max(0.0, g_FocusParams.w);
	if (radiusPx <= 0.05) {
		gl_FragColor = source;
		return;
	}

	float aspect = max(g_Texture0Resolution.x, 1.0) / max(g_Texture0Resolution.y, 1.0);
	vec2 delta = (v_TexCoord - g_FocusCenter) * vec2(aspect, 1.0);
	float dist;
	if (g_FocusMode < 0.5) {
		// Spot / face ellipse focus mask
		vec2 spotDelta = vec2(delta.x / max(g_FocusSpotAspect, 0.25), delta.y);
		dist = length(spotDelta);
	} else if (g_FocusMode < 1.5) {
		// Rotatable tilt-shift band
		vec2 normal = vec2(-sin(angle), cos(angle));
		dist = abs(dot(delta, normal));
	} else {
		// Depth-plane horizontal focus with gentle radial bias
		dist = abs(v_TexCoord.y - g_FocusCenter.y) + 0.18 * abs(v_TexCoord.x - g_FocusCenter.x);
	}

	float blurFactor = smoothstep(bandWidth * 0.5, bandWidth * 0.5 + falloff, dist);
	if (blurFactor <= 0.001) {
		gl_FragColor = source;
		return;
	}

	vec2 res = max(g_Texture0Resolution.xy, vec2(1.0, 1.0));
	vec2 texel = (blurFactor * radiusPx * CREATOR_FOCUS_KERNEL_SCALE) / res;
	vec2 halfPixel = 0.5 / res;

	vec3 acc = source.rgb * 0.16;
	float weight = 0.16;

	// Inner 4-tap ring
	vec2 r1 = texel * 0.48;
	acc += sampleClamped(v_TexCoord + vec2(r1.x, 0.0), halfPixel) * 0.09;
	acc += sampleClamped(v_TexCoord - vec2(r1.x, 0.0), halfPixel) * 0.09;
	acc += sampleClamped(v_TexCoord + vec2(0.0, r1.y), halfPixel) * 0.09;
	acc += sampleClamped(v_TexCoord - vec2(0.0, r1.y), halfPixel) * 0.09;
	weight += 0.36;

#if CREATOR_FOCUS_SAMPLE_CAP >= 9
	// Outer bokeh ring
	vec2 r2 = texel;
	vec2 d2 = texel * 0.70710678;
	acc += sampleClamped(v_TexCoord + vec2(r2.x, 0.0), halfPixel) * 0.06;
	acc += sampleClamped(v_TexCoord - vec2(r2.x, 0.0), halfPixel) * 0.06;
	acc += sampleClamped(v_TexCoord + vec2(0.0, r2.y), halfPixel) * 0.06;
	acc += sampleClamped(v_TexCoord - vec2(0.0, r2.y), halfPixel) * 0.06;
	weight += 0.24;
#if CREATOR_FOCUS_SAMPLE_CAP >= 13
	acc += sampleClamped(v_TexCoord + vec2(d2.x, d2.y), halfPixel) * 0.06;
	acc += sampleClamped(v_TexCoord + vec2(-d2.x, d2.y), halfPixel) * 0.06;
	acc += sampleClamped(v_TexCoord + vec2(d2.x, -d2.y), halfPixel) * 0.06;
	acc += sampleClamped(v_TexCoord + vec2(-d2.x, -d2.y), halfPixel) * 0.06;
	weight += 0.24;
#endif
#endif

	gl_FragColor = vec4(acc / weight, source.a);
}
