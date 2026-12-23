uniform sampler2D g_Texture0; // {"hidden":true}
uniform vec4 g_Texture0Resolution;
uniform float g_Time;
uniform float g_KaleidoIntensity; // {"material":"intensity","label":"Kaleidoscope intensity","default":1,"range":[0,1]}
uniform float g_KaleidoSegments; // {"material":"segments","label":"Segments","default":6,"range":[3,16]}
uniform vec2 g_KaleidoPivot; // {"material":"pivot","label":"Pivot","default":"0.5 0.5"}
uniform float g_KaleidoRotation; // {"material":"rotation","label":"Rotation (rad)","default":0,"range":[-3.14159,3.14159]}
uniform float g_KaleidoSpeed; // {"material":"speed","label":"Rotation speed","default":0.15,"range":[-2,2]}
uniform float g_KaleidoScale; // {"material":"scale","label":"Scale","default":1,"range":[0.25,3]}
varying vec2 v_TexCoord;

float atan2Safe(float y, float x) {
	const float PI = 3.14159265359;
	if (abs(x) < 0.00001) {
		return y >= 0.0 ? (PI * 0.5) : (-PI * 0.5);
	}
	float a = atan(y / x);
	if (x < 0.0) {
		a += (y >= 0.0 ? PI : -PI);
	}
	return a;
}

float wrapMod(float x, float y) {
	return x - y * floor(x / y);
}

vec2 mirrorUv(vec2 uv) {
	vec2 m = uv - 2.0 * floor(uv * 0.5);
	return vec2(1.0, 1.0) - abs(m - vec2(1.0, 1.0));
}

void main() {
	vec4 source = texSample2D(g_Texture0, v_TexCoord);
	float intensity = clamp(g_KaleidoIntensity, 0.0, 1.0);
	if (intensity <= 0.0001) {
		gl_FragColor = source;
		return;
	}

	const float TAU = 6.28318530718;
	vec2 res = max(g_Texture0Resolution.xy, vec2(1.0, 1.0));
	vec2 halfPixel = vec2(0.5, 0.5) / res;
	float aspect = res.x / res.y;

	vec2 pivot = clamp(g_KaleidoPivot, halfPixel, vec2(1.0, 1.0) - halfPixel);
	vec2 delta = (v_TexCoord - pivot) * vec2(aspect, 1.0);
	float radius = length(delta);

	// Clamp the pivot singularity so the center stays completely stable.
	if (radius < 0.0005) {
		vec4 centerSample = texSample2D(g_Texture0, pivot);
		gl_FragColor = vec4(mix(source.rgb, centerSample.rgb, intensity), source.a);
		return;
	}

	float segments = max(3.0, floor(g_KaleidoSegments + 0.5));
	float sector = TAU / segments;
	float angle = atan2Safe(delta.y, delta.x) + g_KaleidoRotation + g_Time * g_KaleidoSpeed;
	angle = wrapMod(angle, TAU);

	// Symmetric triangle fold inside every sector: continuous across all seams including odd counts (e.g. 3).
	float localAngle = wrapMod(angle, sector);
	float foldedAngle = abs(localAngle - sector * 0.5);

	float invScale = 1.0 / max(g_KaleidoScale, 0.25);
	vec2 folded = vec2(cos(foldedAngle), sin(foldedAngle)) * (radius * invScale);
	vec2 mapped = pivot + vec2(folded.x / aspect, folded.y);
	vec2 sampleUv = clamp(mirrorUv(mapped), halfPixel, vec2(1.0, 1.0) - halfPixel);

	vec4 kaleido = texSample2D(g_Texture0, sampleUv);
	gl_FragColor = vec4(mix(source.rgb, kaleido.rgb, intensity), source.a);
}
