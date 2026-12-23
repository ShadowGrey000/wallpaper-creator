uniform sampler2D g_Texture0; // {"hidden":true}
uniform vec4 g_Texture0Resolution;
uniform float g_PixelIntensity; // {"material":"intensity","label":"Pixelation intensity","default":1,"range":[0,1]}
uniform float g_PixelSize; // {"material":"size","label":"Cell size (px)","default":6,"range":[1,64]}
varying vec2 v_TexCoord;

void main() {
	vec4 source = texSample2D(g_Texture0, v_TexCoord);
	float intensity = clamp(g_PixelIntensity, 0.0, 1.0);
	if (intensity <= 0.0001) {
		gl_FragColor = source;
		return;
	}

	vec2 res = max(g_Texture0Resolution.xy, vec2(1.0, 1.0));
	float cell = max(1.0, floor(g_PixelSize + 0.5));
	vec2 halfPixel = vec2(0.5, 0.5) / res;

	// Align grid strictly to image origin (0, 0) using output pixels so cells stay square on any aspect ratio.
	vec2 pixelPos = v_TexCoord * res;
	vec2 cellIndex = floor(pixelPos / cell);
	vec2 cellCenterPx = cellIndex * cell + vec2(0.5 * cell, 0.5 * cell);
	// Snap to the nearest texel center for crisp nearest-like sampling even on linear-filtered targets.
	vec2 snappedPx = floor(cellCenterPx) + vec2(0.5, 0.5);
	vec2 snappedUv = clamp(snappedPx / res, halfPixel, vec2(1.0, 1.0) - halfPixel);

	vec4 quantized = texSample2D(g_Texture0, snappedUv);
	gl_FragColor = vec4(mix(source.rgb, quantized.rgb, intensity), source.a);
}
