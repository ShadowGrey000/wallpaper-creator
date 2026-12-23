uniform sampler2D g_Texture0; // {"hidden":true}
uniform vec4 g_Texture0Resolution;
uniform float g_DreamIntensity; // {"material":"intensity","label":"Dream diffusion intensity","default":0.38,"range":[0,1]}
uniform float g_DreamThreshold; // {"material":"threshold","label":"Bright threshold","default":0.55,"range":[0,0.95]}
uniform float g_DreamRadius; // {"material":"radius","label":"Diffusion radius","default":8,"range":[1,24]}
uniform vec3 g_DreamTint; // {"material":"tint","label":"Soft tint","type":"color","default":"1 0.94 0.98"}
varying vec2 v_TexCoord;

#define CREATOR_DREAM_SAMPLE_CAP 9
#define CREATOR_DREAM_KERNEL_SCALE 1.0

vec3 sampleBright(vec2 uv, vec2 halfPixel, float threshold) {
	vec3 c = texSample2D(g_Texture0, clamp(uv, halfPixel, vec2(1.0, 1.0) - halfPixel)).rgb;
	float luma = dot(c, vec3(0.2126, 0.7152, 0.0722));
	float mask = smoothstep(threshold, min(1.0, threshold + 0.35), luma);
	return c * mask;
}

void main() {
	vec4 source = texSample2D(g_Texture0, v_TexCoord);
	float intensity = clamp(g_DreamIntensity, 0.0, 1.0);
	if (intensity <= 0.0001) {
		gl_FragColor = source;
	} else {

	vec2 res = max(g_Texture0Resolution.xy, vec2(1.0, 1.0));
	vec2 halfPixel = vec2(0.5, 0.5) / res;
	float threshold = clamp(g_DreamThreshold, 0.0, 0.95);

	// Downsampled coarse grid blur of bright regions for a soft halation veil distinct from engine bloom.
	vec2 stride = (max(1.0, g_DreamRadius) * 2.0 * CREATOR_DREAM_KERNEL_SCALE) / res;
	vec2 coarseUv = (floor(v_TexCoord * (res * 0.5)) + vec2(0.5, 0.5)) / (res * 0.5);

	vec3 acc = sampleBright(coarseUv, halfPixel, threshold) * 0.24;
	float weight = 0.24;

	acc += sampleBright(coarseUv + vec2(stride.x, 0.0), halfPixel, threshold) * 0.12;
	acc += sampleBright(coarseUv - vec2(stride.x, 0.0), halfPixel, threshold) * 0.12;
	acc += sampleBright(coarseUv + vec2(0.0, stride.y), halfPixel, threshold) * 0.12;
	acc += sampleBright(coarseUv - vec2(0.0, stride.y), halfPixel, threshold) * 0.12;
	weight += 0.48;

#if CREATOR_DREAM_SAMPLE_CAP >= 9
	vec2 diag = stride * 0.70710678;
	acc += sampleBright(coarseUv + vec2(diag.x, diag.y), halfPixel, threshold) * 0.07;
	acc += sampleBright(coarseUv + vec2(-diag.x, diag.y), halfPixel, threshold) * 0.07;
	acc += sampleBright(coarseUv + vec2(diag.x, -diag.y), halfPixel, threshold) * 0.07;
	acc += sampleBright(coarseUv + vec2(-diag.x, -diag.y), halfPixel, threshold) * 0.07;
	weight += 0.28;
#endif

	vec3 glow = (acc / weight) * g_DreamTint;

	// Highlight-preserving soft veil: dark pixels stay untouched, bright detail rolls off smoothly without clipping.
	vec3 headroom = vec3(1.0, 1.0, 1.0) - clamp(source.rgb, 0.0, 1.0);
	vec3 diffused = clamp(source.rgb + glow * headroom * (intensity * 0.85), 0.0, 1.0);
	gl_FragColor = vec4(diffused, source.a);
	}
}
