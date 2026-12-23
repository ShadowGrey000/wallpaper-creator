uniform sampler2D g_Texture0; // {"hidden":true}
uniform vec4 g_Texture0Resolution;
uniform float g_Time;
uniform float g_CrtCurvature; // {"material":"curvature","label":"Barrel curvature","default":0.16,"range":[0,0.45]}
uniform float g_CrtPhosphor; // {"material":"phosphor","label":"Phosphor mask","default":0.35,"range":[0,1]}
uniform float g_CrtScanlines; // {"material":"scanlines","label":"CRT scanlines","default":0.22,"range":[0,0.6]}
uniform float g_CrtScanlineDensity; // {"material":"density","label":"Scanline spacing","default":4,"range":[2,12]}
uniform float g_CrtFlicker; // {"material":"flicker","label":"CRT flicker","default":0,"range":[0,0.12]}
uniform float g_CrtCornerRadius; // {"material":"cornerradius","label":"Corner rounding","default":0.06,"range":[0,0.2]}
uniform vec3 g_CrtBorderColor; // {"material":"bordercolor","label":"Border fill","type":"color","default":"0.02 0.02 0.025"}
varying vec2 v_TexCoord;

float roundedRectMask(vec2 uv, float radius) {
	vec2 centered = abs(uv - vec2(0.5, 0.5)) * 2.0;
	float r = clamp(radius * 2.0, 0.0, 0.45);
	vec2 d = max(centered - vec2(1.0 - r, 1.0 - r), vec2(0.0, 0.0));
	float dist = length(d) - r;
	return 1.0 - smoothstep(-0.008, 0.004, dist);
}

void main() {
	vec2 c = v_TexCoord * 2.0 - vec2(1.0, 1.0);
	float r2 = dot(c, c);
	vec2 warped = (c * (1.0 + max(0.0, g_CrtCurvature) * r2)) * 0.5 + vec2(0.5, 0.5);

	// Strict border fill: never wrap or smear edge pixels outside [0, 1].
	if (warped.x < 0.0 || warped.x > 1.0 || warped.y < 0.0 || warped.y > 1.0) {
		gl_FragColor = vec4(g_CrtBorderColor, 1.0);
		return;
	}

	float cornerMask = roundedRectMask(warped, g_CrtCornerRadius);
	if (cornerMask <= 0.001) {
		gl_FragColor = vec4(g_CrtBorderColor, 1.0);
		return;
	}

	vec2 halfPixel = 0.5 / max(g_Texture0Resolution.xy, vec2(1.0, 1.0));
	vec2 sampleUv = clamp(warped, halfPixel, vec2(1.0, 1.0) - halfPixel);
	vec4 source = texSample2D(g_Texture0, sampleUv);
	vec3 color = source.rgb;

	// Resolution-normalized scanlines and phosphor triad pattern (consistent at 1080p and 4K).
	float normY = warped.y * 1080.0 / max(g_CrtScanlineDensity, 1.0);
	float scan = 0.5 + 0.5 * cos(normY * 6.2831853);
	color *= 1.0 - clamp(g_CrtScanlines, 0.0, 0.6) * scan;

	float normX = warped.x * 1920.0 / 3.0;
	float triad = normX * 6.2831853;
	vec3 mask = vec3(
		0.72 + 0.28 * cos(triad),
		0.72 + 0.28 * cos(triad - 2.0943951),
		0.72 + 0.28 * cos(triad + 2.0943951)
	);
	color *= mix(vec3(1.0, 1.0, 1.0), mask, clamp(g_CrtPhosphor, 0.0, 1.0));

	if (g_CrtFlicker > 0.0001) {
		float amp = clamp(g_CrtFlicker, 0.0, 0.12);
		float wave = 0.5 + 0.5 * sin(g_Time * 62.831853) * cos(g_Time * 19.3);
		color *= 1.0 - amp * wave;
	}

	// Subtle bezel vignette near the curved glass edge.
	float edgeShade = smoothstep(0.72, 1.02, max(abs(warped.x * 2.0 - 1.0), abs(warped.y * 2.0 - 1.0)));
	color *= 1.0 - 0.18 * edgeShade;

	gl_FragColor = vec4(mix(g_CrtBorderColor, color, cornerMask), 1.0);
}
