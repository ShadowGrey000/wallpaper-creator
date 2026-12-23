uniform sampler2D g_Texture0; // {"hidden":true}
uniform vec4 g_Texture0Resolution;
uniform float g_Time;
uniform float g_RainGlassRefraction; // {"material":"refraction","label":"Rain refraction","default":0.35,"range":[0,1]}
uniform float g_RainGlassScale; // {"material":"dropletscale","label":"Droplet scale","default":1,"range":[0.4,3]}
uniform float g_RainGlassTrail; // {"material":"traillength","label":"Trail length","default":0.55,"range":[0,1]}
uniform float g_RainGlassDrift; // {"material":"drift","label":"Drift speed","default":1,"range":[0,3]}
uniform float g_RainGlassDensity; // {"material":"density","label":"Droplet density","default":0.6,"range":[0.1,1]}
varying vec2 v_TexCoord;

float hash12(vec2 p) {
	vec3 p3 = fract(vec3(p.xyx) * vec3(0.1031, 0.1030, 0.0973));
	p3 += dot(p3, p3.yzx + 33.33);
	return fract((p3.x + p3.y) * p3.z);
}

vec3 dropletLayer(vec2 uv, float t, float layerScale, float layerSeed, float density, float trailLen) {
	vec2 aspect = vec2(max(g_Texture0Resolution.x, 1.0) / max(g_Texture0Resolution.y, 1.0), 1.0);
	vec2 grid = uv * aspect * layerScale;
	vec2 scroll = vec2(0.0, -t * 0.65);
	vec2 gv = grid + scroll;
	vec2 cell = floor(gv);
	vec2 local = fract(gv) - vec2(0.5, 0.5);

	float n = hash12(cell + layerSeed);
	float active = step(1.0 - density, n);
	if (active <= 0.0) return vec3(0.0, 0.0, 0.0);

	float speed = 0.55 + 0.85 * hash12(cell + layerSeed + 17.3);
	float phase = t * speed * 0.35 + n * 6.2831853;
	float wobble = sin(grid.y * 1.9 + n * 18.0) * 0.18 * (0.5 + 0.5 * sin(phase));
	float dropX = (hash12(cell + layerSeed + 5.7) - 0.5) * 0.56 + wobble;
	float dropY = sin(phase + sin(phase * 0.5)) * 0.34;

	vec2 toDrop = local - vec2(dropX, dropY);
	vec2 stretched = vec2(toDrop.x, toDrop.y * 0.68);
	float dropDist = length(stretched);
	float dropMask = smoothstep(0.17, 0.04, dropDist);
	vec2 offset = toDrop * dropMask * 2.1;
	float spec = smoothstep(0.11, 0.01, length(toDrop - vec2(-0.04, -0.05))) * dropMask;

	// Trailing micro-beads behind the sliding droplet.
	float trailSpan = max(0.05, trailLen * 0.55);
	float behind = local.y - dropY;
	if (trailLen > 0.01 && behind > 0.0 && behind < trailSpan) {
		float beadCoord = (local.y - dropY) * 7.5;
		float beadId = floor(beadCoord);
		float beadLocalY = fract(beadCoord) - 0.5;
		float beadGate = step(0.42, hash12(vec2(cell.x + beadId * 3.1, cell.y + layerSeed * 1.7)));
		float fade = 1.0 - smoothstep(0.0, trailSpan, behind);
		vec2 toBead = vec2(local.x - dropX, beadLocalY * 0.34);
		float beadMask = smoothstep(0.095, 0.025, length(toBead)) * fade * beadGate;
		offset += toBead * beadMask * 1.1;
		spec += beadMask * 0.35;
	}

	return vec3(offset, spec) * active;
}

void main() {
	if (g_RainGlassRefraction <= 0.0001) {
		gl_FragColor = texSample2D(g_Texture0, v_TexCoord);
		return;
	}

	float t = g_Time * g_RainGlassDrift;
	float invScale = 1.0 / max(g_RainGlassScale, 0.35);
	vec3 layerA = dropletLayer(v_TexCoord, t, 7.0 * invScale, 11.4, g_RainGlassDensity, g_RainGlassTrail);
	vec3 layerB = dropletLayer(v_TexCoord + vec2(0.37, 0.19), t * 0.72, 13.0 * invScale, 43.9, g_RainGlassDensity * 0.85, g_RainGlassTrail * 0.85);

	vec2 offset = layerA.xy + layerB.xy * 0.72;
	float spec = clamp((layerA.z + layerB.z * 0.65) * 0.22 * g_RainGlassRefraction, 0.0, 0.35);

	vec2 halfPixel = 0.5 / max(g_Texture0Resolution.xy, vec2(1.0, 1.0));
	vec2 sampleUv = clamp(v_TexCoord + offset * g_RainGlassRefraction * 0.06, halfPixel, vec2(1.0, 1.0) - halfPixel);
	vec4 color = texSample2D(g_Texture0, sampleUv);
	gl_FragColor = vec4(clamp(color.rgb + vec3(spec, spec, spec), 0.0, 1.0), color.a);
}
