uniform sampler2D g_Texture0; // {"hidden":true}
uniform float g_SelMonoIntensity; // {"material":"intensity","label":"Selective monochrome intensity","default":1,"range":[0,1]}
uniform float g_SelMonoHue; // {"material":"hue","label":"Target hue (deg)","default":0,"range":[0,360]}
uniform float g_SelMonoWidth; // {"material":"width","label":"Hue width (deg)","default":24,"range":[1,180]}
uniform float g_SelMonoFeather; // {"material":"feather","label":"Hue feather (deg)","default":18,"range":[0,90]}
uniform float g_SelMonoSatFloor; // {"material":"satfloor","label":"Saturation floor","default":0.15,"range":[0,0.5]}
varying vec2 v_TexCoord;

void main() {
	vec4 source = texSample2D(g_Texture0, v_TexCoord);
	float intensity = clamp(g_SelMonoIntensity, 0.0, 1.0);
	if (intensity <= 0.0001) {
		gl_FragColor = source;
		return;
	}

	vec3 rgb = clamp(source.rgb, 0.0, 1.0);
	float luma = dot(rgb, vec3(0.2126, 0.7152, 0.0722));
	float brightest = max(rgb.r, max(rgb.g, rgb.b));
	float darkest = min(rgb.r, min(rgb.g, rgb.b));
	float chroma = brightest - darkest;

	if (chroma <= 0.00001) {
		gl_FragColor = vec4(mix(source.rgb, vec3(luma, luma, luma), intensity), source.a);
		return;
	}

	float hue;
	if (brightest == rgb.r) {
		hue = (rgb.g - rgb.b) / chroma;
	} else if (brightest == rgb.g) {
		hue = 2.0 + (rgb.b - rgb.r) / chroma;
	} else {
		hue = 4.0 + (rgb.r - rgb.g) / chroma;
	}
	hue = hue / 6.0;
	hue = hue - floor(hue);

	float targetHue = g_SelMonoHue / 360.0;
	targetHue = targetHue - floor(targetHue);

	// Shortest angular distance across the 0/360 red wraparound boundary.
	float rawDiff = abs(hue - targetHue);
	float hueDistDeg = min(rawDiff, 1.0 - rawDiff) * 360.0;

	float sat = chroma / max(brightest, 0.00001);
	float width = max(0.5, g_SelMonoWidth);
	float feather = max(0.5, g_SelMonoFeather);
	float hueMask = 1.0 - smoothstep(width, width + feather, hueDistDeg);
	float satMask = smoothstep(g_SelMonoSatFloor, g_SelMonoSatFloor + 0.08, sat);
	float keep = hueMask * satMask;

	vec3 mono = mix(vec3(luma, luma, luma), rgb, keep);
	gl_FragColor = vec4(mix(source.rgb, mono, intensity), source.a);
}
