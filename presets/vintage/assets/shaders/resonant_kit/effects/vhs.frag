uniform sampler2D g_Texture0; // {"hidden":true}
uniform vec4 g_Texture0Resolution;
uniform float g_Time;
uniform float g_VhsIntensity; // {"material":"intensity","label":"VHS intensity","default":0.55,"range":[0,1]}
uniform float g_VhsSpeed; // {"material":"speed","label":"Tape speed","default":1,"range":[0.1,4]}
uniform float g_VhsDistortion; // {"material":"distortion","label":"Tracking distortion","default":0.45,"range":[0,1]}
uniform float g_VhsChromaBleed; // {"material":"chromableed","label":"Chroma bleed","default":0.45,"range":[0,1]}
uniform float g_VhsGrainHeadroom; // {"material":"grainheadroom","label":"Noise headroom","default":1,"range":[0,1]}
varying vec2 v_TexCoord;

float vhsHash(vec2 p) {
	vec3 p3 = vec3(p.x, p.y, p.x + p.y) * vec3(0.1031, 0.1030, 0.0973);
	p3 = p3 - floor(p3);
	p3 += dot(p3, p3.yzx + 33.33);
	float n = (p3.x + p3.y) * p3.z;
	return n - floor(n);
}

void main() {
	vec4 source = texSample2D(g_Texture0, v_TexCoord);
	float intensity = clamp(g_VhsIntensity, 0.0, 1.0);
	if (intensity <= 0.0001) {
		gl_FragColor = source;
	} else {

	vec2 res = max(g_Texture0Resolution.xy, vec2(1.0, 1.0));
	vec2 pixel = vec2(1.0, 1.0) / res;
	vec2 halfPixel = 0.5 * pixel;

	float t = g_Time * max(0.05, g_VhsSpeed);
	float distortion = clamp(g_VhsDistortion, 0.0, 1.0) * intensity;
	float chromaAmt = clamp(g_VhsChromaBleed, 0.0, 1.0) * intensity;

	// Drifting horizontal tracking bands animated purely from elapsed time.
	float bandPhase1 = v_TexCoord.y - t * 0.11;
	bandPhase1 = bandPhase1 - floor(bandPhase1);
	float band1 = smoothstep(0.0, 0.035, bandPhase1) * (1.0 - smoothstep(0.035, 0.10, bandPhase1));

	float bandPhase2 = v_TexCoord.y + t * 0.23 + 0.37;
	bandPhase2 = bandPhase2 - floor(bandPhase2);
	float band2 = smoothstep(0.0, 0.015, bandPhase2) * (1.0 - smoothstep(0.015, 0.045, bandPhase2));

	float tracking = clamp(band1 + 0.65 * band2, 0.0, 1.0);
	float lineIdx = floor(v_TexCoord.y * 240.0);
	float tick = floor(t * 24.0);
	float jitter = (vhsHash(vec2(lineIdx, tick)) - 0.5) * 2.0;

	// Horizontal tape wobble and tracking tear, clamped to texture bounds.
	float wobble = sin(v_TexCoord.y * 28.0 + t * 4.5) * 0.0012 * distortion;
	float tear = jitter * (0.002 + 0.018 * tracking) * distortion;
	vec2 baseUv = clamp(vec2(v_TexCoord.x + wobble + tear, v_TexCoord.y), halfPixel, vec2(1.0, 1.0) - halfPixel);

	vec3 centerRgb = texSample2D(g_Texture0, baseUv).rgb;

	// Horizontal chroma bleed: shift and soften color channels relative to luma.
	float bleedPx = (2.0 + 7.0 * chromaAmt + 5.0 * tracking * distortion) * pixel.x;
	vec3 leftRgb = texSample2D(g_Texture0, clamp(baseUv - vec2(bleedPx, 0.0), halfPixel, vec2(1.0, 1.0) - halfPixel)).rgb;
	vec3 rightRgb = texSample2D(g_Texture0, clamp(baseUv + vec2(bleedPx, 0.0), halfPixel, vec2(1.0, 1.0) - halfPixel)).rgb;

	float luma = dot(centerRgb, vec3(0.2126, 0.7152, 0.0722));
	vec3 blurredChroma = (leftRgb + centerRgb + rightRgb) * 0.3333333 - dot((leftRgb + centerRgb + rightRgb) * 0.3333333, vec3(0.2126, 0.7152, 0.0722));
	vec3 splitColor = vec3(rightRgb.r, centerRgb.g, leftRgb.b);
	vec3 color = mix(centerRgb, vec3(luma, luma, luma) + blurredChroma, chromaAmt * 0.65);
	color = mix(color, splitColor, chromaAmt * (0.28 + 0.35 * tracking));

	// Tape snow/noise scaled by headroom so existing Film grain is not doubled.
	float noise = vhsHash(vec2(floor(v_TexCoord.x * 320.0), lineIdx) + vec2(tick * 1.7, tick * 3.1));
	float snow = smoothstep(0.76, 0.99, noise) * tracking * (0.35 + 0.45 * distortion);
	float fineNoise = (noise - 0.5) * 0.12 * clamp(g_VhsGrainHeadroom, 0.0, 1.0) * intensity;
	color = clamp(color + vec3(fineNoise + snow, fineNoise + snow, fineNoise + snow), 0.0, 1.0);

	gl_FragColor = vec4(mix(source.rgb, color, intensity), source.a);
	}
}
