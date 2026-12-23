uniform sampler2D g_Texture0; // {"hidden":true}
uniform vec4 g_Texture0Resolution;
uniform vec4 g_FlashlightPointer; // {"material":"pointer","label":"Pointer (u,v,presence,aspect)","default":"0.5 0.5 0 1.77778"}
uniform float g_FlashlightMode; // {"material":"mode","label":"Mode (0=reveal,1=blurOut,2=blurIn,3=revealBlur)","default":0,"range":[0,3]}
uniform vec4 g_FlashlightParams; // {"material":"params","label":"Params (radius,feather,intensity,blur)","default":"0.22 0.10 0.65 8"}
varying vec2 v_TexCoord;

#define CREATOR_FLASHLIGHT_SAMPLE_CAP 9
#define CREATOR_FLASHLIGHT_KERNEL_SCALE 1.0

vec4 sampleClamped(vec2 uv, vec2 halfPixel) {
	return texSample2D(g_Texture0, clamp(uv, halfPixel, vec2(1.0, 1.0) - halfPixel));
}

vec3 sampleBlur(vec2 uv, vec2 res, vec2 halfPixel, float blurPx) {
	vec2 stride = (max(0.5, blurPx) * CREATOR_FLASHLIGHT_KERNEL_SCALE) / res;
	vec3 acc = sampleClamped(uv, halfPixel).rgb * 0.24;
	float weight = 0.24;

	acc += sampleClamped(uv + vec2(stride.x, 0.0), halfPixel).rgb * 0.12;
	acc += sampleClamped(uv - vec2(stride.x, 0.0), halfPixel).rgb * 0.12;
	acc += sampleClamped(uv + vec2(0.0, stride.y), halfPixel).rgb * 0.12;
	acc += sampleClamped(uv - vec2(0.0, stride.y), halfPixel).rgb * 0.12;
	weight += 0.48;

#if CREATOR_FLASHLIGHT_SAMPLE_CAP >= 9
	vec2 diag = stride * 0.70710678;
	acc += sampleClamped(uv + vec2(diag.x, diag.y), halfPixel).rgb * 0.07;
	acc += sampleClamped(uv + vec2(-diag.x, diag.y), halfPixel).rgb * 0.07;
	acc += sampleClamped(uv + vec2(diag.x, -diag.y), halfPixel).rgb * 0.07;
	acc += sampleClamped(uv + vec2(-diag.x, -diag.y), halfPixel).rgb * 0.07;
	weight += 0.28;
#endif

	return acc / weight;
}

void main() {
	vec4 source = texSample2D(g_Texture0, v_TexCoord);
	float presence = clamp(g_FlashlightPointer.z, 0.0, 1.0);
	float intensity = clamp(g_FlashlightParams.z, 0.0, 1.0);
	float eff = presence * intensity;
	if (eff <= 0.0001) {
		gl_FragColor = source;
		return;
	}

	vec2 res = max(g_Texture0Resolution.xy, vec2(1.0, 1.0));
	float aspect = res.x / res.y;
	vec2 delta = vec2((v_TexCoord.x - g_FlashlightPointer.x) * aspect, v_TexCoord.y - g_FlashlightPointer.y);
	float dist = length(delta);

	float radius = max(g_FlashlightParams.x, 0.02);
	float feather = max(g_FlashlightParams.y, 0.005);
	float inside = 1.0 - smoothstep(max(0.0, radius - feather), radius + feather, dist);

	float mode = g_FlashlightMode;
	float blurWeight = 0.0;
	if (mode >= 0.5 && mode < 1.5) {
		blurWeight = (1.0 - inside) * eff;
	} else if (mode >= 1.5 && mode < 2.5) {
		blurWeight = inside * eff;
	} else if (mode >= 2.5) {
		blurWeight = (1.0 - inside) * eff;
	}

	vec3 color = source.rgb;
	if (blurWeight > 0.001 && g_FlashlightParams.w > 0.05) {
		vec2 halfPixel = vec2(0.5, 0.5) / res;
		vec3 blurred = sampleBlur(v_TexCoord, res, halfPixel, g_FlashlightParams.w);
		color = mix(color, blurred, clamp(blurWeight, 0.0, 1.0));
	}

	if (mode < 0.5 || mode >= 2.5) {
		float dim = 1.0 - eff * (1.0 - inside);
		color *= clamp(dim, 0.0, 1.0);
	}

	gl_FragColor = vec4(clamp(color, 0.0, 1.0), source.a);
}
