uniform sampler2D g_Texture0; // {"hidden":true}
uniform sampler2D g_Texture1; // {"hidden":true}
uniform vec4 g_Texture1Resolution;
uniform float g_LutIntensity; // {"material":"intensity","label":"LUT intensity","default":0.75,"range":[0,1]}
varying vec2 v_TexCoord;

vec3 sampleLut3d(vec3 rgb) {
	float size = max(2.0, g_Texture1Resolution.y);
	float maxIdx = size - 1.0;
	vec3 c = clamp(rgb, 0.0, 1.0);
	float blue = c.b * maxIdx;
	float b0 = floor(blue);
	float b1 = min(maxIdx, b0 + 1.0);
	float bf = blue - b0;

	float stripWidth = size * size;
	float uOffset = (0.5 + c.r * maxIdx) / stripWidth;
	float vCoord = (0.5 + c.g * maxIdx) / size;

	vec3 s0 = texSample2D(g_Texture1, vec2(uOffset + b0 / size, vCoord)).rgb;
	vec3 s1 = texSample2D(g_Texture1, vec2(uOffset + b1 / size, vCoord)).rgb;
	return mix(s0, s1, bf);
}

void main() {
	vec4 source = texSample2D(g_Texture0, v_TexCoord);
	if (g_LutIntensity <= 0.0001) {
		gl_FragColor = source;
		return;
	}
	vec3 graded = sampleLut3d(source.rgb);
	gl_FragColor = vec4(mix(source.rgb, graded, clamp(g_LutIntensity, 0.0, 1.0)), source.a);
}
