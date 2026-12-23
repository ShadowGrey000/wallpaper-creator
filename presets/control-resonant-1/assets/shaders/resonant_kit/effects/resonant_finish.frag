uniform sampler2D g_Texture0; // {"hidden":true}
uniform vec4 g_Texture0Resolution;
uniform float g_VignetteStrength; // {"material":"vignette","label":"Vignette","default":0,"range":[0,1]}
uniform float g_VignetteFeather; // {"material":"feather","label":"Vignette feather","default":0.55,"range":[0.15,0.9]}
uniform vec3 g_VignetteColor; // {"material":"vignettecolor","label":"Vignette color","type":"color","default":"0 0 0"}
uniform float g_Time;
uniform float g_GlitchStrength; // {"material":"glitchstrength","label":"Glitch","default":0,"range":[0,1]}
uniform float g_GlitchRadius; // {"material":"glitchradius","label":"Glitch edge radius","default":0.95,"range":[0,1.4]}
uniform float g_GlitchFeather; // {"material":"glitchfeather","label":"Glitch feather","default":0.45,"range":[0.05,1]}
uniform float g_GlitchFrequency; // {"material":"glitchfrequency","label":"Glitch bursts per second","default":0.6,"range":[0.1,4]}
uniform float g_GlitchDuty; // {"material":"glitchduty","label":"Glitch active time (%)","default":25,"range":[5,100]}
uniform float g_GlitchSpeed; // {"material":"glitchspeed","label":"Glitch changes per second","default":14,"range":[1,40]}
uniform float g_GlitchHeight; // {"material":"glitchheight","label":"Glitch band height (px)","default":18,"range":[1,160]}
uniform float g_GlitchDensity; // {"material":"glitchdensity","label":"Glitch band density","default":0.35,"range":[0.05,1]}
uniform float g_GlitchShift; // {"material":"glitchshift","label":"Glitch shift (px)","default":36,"range":[0,200]}
uniform float g_GlitchSplit; // {"material":"glitchsplit","label":"Glitch RGB split (px)","default":9,"range":[0,64]}
uniform float g_ScanlineStrength; // {"material":"scanlines","label":"Scanlines","default":0,"range":[0,0.5]}
uniform float g_ScanlineSpacing; // {"material":"spacing","label":"Scanline spacing","default":5,"range":[3,16]}
uniform vec3 g_ScanlineColor; // {"material":"scanlinecolor","label":"Scanline color","type":"color","default":"0 0 0"}
uniform float g_SceneSaturation; // {"material":"saturation","label":"Scene saturation","default":1,"range":[0,2]}
uniform vec3 g_SceneTint; // {"material":"tint","label":"Scene tint","type":"color","default":"1 1 1"}
uniform float g_SceneTintStrength; // {"material":"tintstrength","label":"Tint strength","default":0,"range":[0,1]}
uniform float g_GradeMix; // {"material":"grademix","label":"Grade intensity","default":1,"range":[0,1]}
uniform float g_Exposure; // {"material":"exposure","label":"Exposure","default":0,"range":[-3,3]}
uniform float g_Contrast; // {"material":"contrast","label":"Contrast","default":1,"range":[0.5,2]}
uniform float g_Gamma; // {"material":"gamma","label":"Midtone gamma","default":1,"range":[0.5,2]}
uniform float g_Temperature; // {"material":"temperature","label":"Temperature","default":0,"range":[-1,1]}
uniform float g_WhiteBalanceTint; // {"material":"wbtint","label":"Green to magenta","default":0,"range":[-1,1]}
uniform float g_Vibrance; // {"material":"vibrance","label":"Vibrance","default":0,"range":[-1,1]}
uniform float g_GlobalHue; // {"material":"hue","label":"Global hue","default":0,"range":[-180,180]}
uniform float g_WarmHue; // {"material":"warmhue","label":"Red and orange hue","default":0,"range":[-180,180]}
uniform float g_CoolHue; // {"material":"coolhue","label":"Cyan and blue hue","default":0,"range":[-180,180]}
uniform vec3 g_ShadowTint; // {"material":"shadowtint","label":"Shadow tint","type":"color","default":"1 1 1"}
uniform vec3 g_MidtoneTint; // {"material":"midtonetint","label":"Midtone tint","type":"color","default":"1 1 1"}
uniform vec3 g_HighlightTint; // {"material":"highlighttint","label":"Highlight tint","type":"color","default":"1 1 1"}
uniform float g_TonalBalance; // {"material":"tonalbalance","label":"Tonal balance","default":0,"range":[-1,1]}
varying vec2 v_TexCoord;

float luminance(vec3 rgb) {
	return dot(rgb, vec3(0.2126, 0.7152, 0.0722));
}

float hueWeight(float hue, float target) {
	float delta = hue - target + 0.5;
	float hueDistance = abs(delta - floor(delta) - 0.5);
	return 1.0 - smoothstep(0.05, 0.20, hueDistance);
}

vec3 shiftHues(vec3 rgb) {
	float brightest = max(rgb.r, max(rgb.g, rgb.b));
	float darkest = min(rgb.r, min(rgb.g, rgb.b));
	float chroma = brightest - darkest;
	if (chroma <= 0.00001) return rgb;

	float hue;
	if (brightest == rgb.r) {
		hue = (rgb.g - rgb.b) / chroma;
	} else if (brightest == rgb.g) {
		hue = 2.0 + (rgb.b - rgb.r) / chroma;
	} else {
		hue = 4.0 + (rgb.r - rgb.g) / chroma;
	}
	hue /= 6.0;
	hue -= floor(hue);
	float warm = hueWeight(hue, 0.045);
	float cool = hueWeight(hue, 0.56);
	hue += (g_GlobalHue + warm * g_WarmHue + cool * g_CoolHue) / 360.0;
	vec3 shifted = hue + vec3(0.0, 0.66666667, 0.33333333);
	vec3 wheel = (shifted - floor(shifted)) * 6.0;
	vec3 primary = clamp(abs(wheel - 3.0) - 1.0, 0.0, 1.0);
	return darkest + chroma * primary;
}

vec3 gradeScene(vec3 original) {
	if (g_GradeMix <= 0.0) return original;
	vec3 balance = vec3(
		0.55 * g_Temperature + 0.12 * g_WhiteBalanceTint,
		-0.28 * g_WhiteBalanceTint,
		-0.55 * g_Temperature + 0.12 * g_WhiteBalanceTint
	);
	vec3 rgb = original * exp2(balance + g_Exposure);
	rgb = max((rgb - 0.45) * g_Contrast + 0.45, 0.0);
	float exponent = 1.0 / g_Gamma;
	rgb = pow(rgb, vec3(exponent, exponent, exponent));

	if (g_GlobalHue != 0.0 || g_WarmHue != 0.0 || g_CoolHue != 0.0) rgb = shiftHues(rgb);
	float luma = luminance(rgb);
	float peak = max(rgb.r, max(rgb.g, rgb.b));
	float chroma = peak - min(rgb.r, min(rgb.g, rgb.b));
	float headroom = 1.0 - clamp(chroma / max(peak, 0.00001), 0.0, 1.0);
	float saturation = g_SceneSaturation * (1.0 + g_Vibrance * headroom);
	rgb = max(mix(vec3(luma, luma, luma), rgb, saturation), 0.0);

	float tone = luma + 0.24 * g_TonalBalance;
	float shadows = 1.0 - smoothstep(0.06, 0.48, tone);
	float highlights = smoothstep(0.48, 0.92, tone);
	vec3 rangeTint = g_ShadowTint * shadows + g_HighlightTint * highlights
		+ g_MidtoneTint * (1.0 - shadows - highlights);
	rgb *= rangeTint;
	rgb = mix(rgb, rgb * g_SceneTint, g_SceneTintStrength);
	return mix(original, rgb, g_GradeMix);
}

float glitchNoise(float row, float tick) {
	vec3 p = vec3(row, tick, row + tick) * vec3(0.1031, 0.1030, 0.0973);
	p = p - floor(p);
	p += dot(p, p.yzx + 33.33);
	float n = (p.x + p.y) * p.z;
	return n - floor(n);
}

vec3 glitchScene(vec3 original, float radius, vec2 uv) {
	if (g_GlitchStrength <= 0.0) return original;
	float cycle = g_Time * g_GlitchFrequency;
	float phase = cycle - floor(cycle);
	float duty = g_GlitchDuty * 0.01;
	float burst = 1.0;
	if (duty < 1.0) {
		if (phase >= duty) return original;
		burst = 1.0 - smoothstep(0.6, 1.0, phase / duty);
	}

	// A zero radius extends the distortion across the entire image.
	float edge = 1.0;
	if (g_GlitchRadius > 0.0) {
		edge = smoothstep(max(0.0, g_GlitchRadius - g_GlitchFeather), g_GlitchRadius, radius);
	}
	float tick = floor(g_Time * g_GlitchSpeed);
	float row = floor(uv.y * g_Texture0Resolution.y / max(1.0, g_GlitchHeight));
	if (edge <= 0.0 || glitchNoise(row, tick) >= g_GlitchDensity) return original;

	float amount = edge * burst * g_GlitchStrength;
	float jitter = 2.0 * glitchNoise(row + 19.0, tick + 7.0) - 1.0;
	float pixel = 1.0 / max(1.0, g_Texture0Resolution.x);
	float center = uv.x + jitter * g_GlitchShift * amount * pixel;
	float split = g_GlitchSplit * amount * pixel;
	vec3 x = clamp(vec3(center + split, center, center - split), 0.5 * pixel, 1.0 - 0.5 * pixel);
	vec3 shifted = texSample2D(g_Texture0, vec2(x.y, uv.y)).rgb;
	if (split > 0.0) {
		shifted.r = texSample2D(g_Texture0, vec2(x.x, uv.y)).r;
		shifted.b = texSample2D(g_Texture0, vec2(x.z, uv.y)).b;
	}
	return mix(original, shifted, amount);
}

void main() {
	vec4 source = texSample2D(g_Texture0, v_TexCoord);
	vec2 centered = v_TexCoord * 2.0 - vec2(1.0, 1.0);
	float radius = length(centered);
	float vignette = g_VignetteStrength * smoothstep(1.0 - g_VignetteFeather, 1.05, radius);
	float phase = v_TexCoord.y * max(g_Texture0Resolution.y, 1.0) / g_ScanlineSpacing;
	float scanline = 0.5 + 0.5 * cos(phase * 6.28318530718);
	vec3 color = gradeScene(glitchScene(source.rgb, radius, v_TexCoord));
	color = mix(color, g_VignetteColor, vignette);
	color = mix(color, g_ScanlineColor, scanline * g_ScanlineStrength);
	gl_FragColor = vec4(color, source.a);
}
