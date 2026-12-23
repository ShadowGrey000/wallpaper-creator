uniform sampler2D g_Texture0; // {"hidden":true}
uniform vec4 g_Texture0Resolution;
uniform float g_LetterboxIntensity; // {"material":"intensity","label":"Letterbox opacity","default":1,"range":[0,1]}
uniform float g_LetterboxTargetAspect; // {"material":"targetaspect","label":"Target aspect ratio","default":2.39,"range":[0,4]}
uniform float g_LetterboxManualFrac; // {"material":"manualfrac","label":"Manual bar fraction","default":0.12,"range":[0,0.45]}
uniform vec3 g_LetterboxColor; // {"material":"color","label":"Matte color","type":"color","default":"0 0 0"}
varying vec2 v_TexCoord;

void main() {
	vec4 source = texSample2D(g_Texture0, v_TexCoord);
	float intensity = clamp(g_LetterboxIntensity, 0.0, 1.0);
	if (intensity <= 0.0001) {
		gl_FragColor = source;
		return;
	}

	vec2 res = max(g_Texture0Resolution.xy, vec2(1.0, 1.0));
	float currentAspect = res.x / res.y;
	float barX = 0.0;
	float barY = 0.0;

	if (g_LetterboxTargetAspect > 0.01) {
		if (g_LetterboxTargetAspect > currentAspect + 0.0005) {
			barY = clamp(0.5 * (1.0 - currentAspect / g_LetterboxTargetAspect), 0.0, 0.45);
		} else if (g_LetterboxTargetAspect < currentAspect - 0.0005) {
			barX = clamp(0.5 * (1.0 - g_LetterboxTargetAspect / currentAspect), 0.0, 0.45);
		}
	} else {
		barY = clamp(g_LetterboxManualFrac, 0.0, 0.45);
	}

	bool inBar = (barY > 0.0001 && (v_TexCoord.y < barY || v_TexCoord.y > 1.0 - barY))
		|| (barX > 0.0001 && (v_TexCoord.x < barX || v_TexCoord.x > 1.0 - barX));
	if (inBar) {
		gl_FragColor = vec4(mix(source.rgb, g_LetterboxColor, intensity), source.a);
	} else {
		gl_FragColor = source;
	}
}
