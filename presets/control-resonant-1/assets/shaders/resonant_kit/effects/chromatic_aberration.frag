uniform sampler2D g_Texture0; // {"hidden":true}
uniform vec4 g_Texture0Resolution;
uniform float g_CaIntensity; // {"material":"intensity","label":"Chromatic aberration intensity","default":0.45,"range":[0,1]}
uniform vec2 g_CaCenter; // {"material":"center","label":"Optical center","default":"0.5 0.5"}
uniform float g_CaSpread; // {"material":"spread","label":"Edge spread (px)","default":8,"range":[0,24]}
varying vec2 v_TexCoord;

void main() {
	vec4 source = texSample2D(g_Texture0, v_TexCoord);
	float intensity = clamp(g_CaIntensity, 0.0, 1.0);
	float spread = max(0.0, g_CaSpread);
	if (intensity <= 0.0001 || spread <= 0.0001) {
		gl_FragColor = source;
		return;
	}

	vec2 res = max(g_Texture0Resolution.xy, vec2(1.0, 1.0));
	vec2 pixel = vec2(1.0, 1.0) / res;
	vec2 halfPixel = 0.5 * pixel;

	vec2 delta = v_TexCoord - g_CaCenter;
	float radius = length(delta);
	if (radius <= 0.00001) {
		gl_FragColor = source;
		return;
	}

	// Radial opposite offset: zero at optical center, scales smoothly with radius.
	vec2 dir = delta / radius;
	float radialScale = clamp(radius * 1.41421356, 0.0, 1.5);
	vec2 offset = dir * (radialScale * radialScale * spread * intensity) * pixel;

	vec2 uvR = clamp(v_TexCoord + offset, halfPixel, vec2(1.0, 1.0) - halfPixel);
	vec2 uvB = clamp(v_TexCoord - offset, halfPixel, vec2(1.0, 1.0) - halfPixel);

	float r = texSample2D(g_Texture0, uvR).r;
	float b = texSample2D(g_Texture0, uvB).b;
	gl_FragColor = vec4(r, source.g, b, source.a);
}
