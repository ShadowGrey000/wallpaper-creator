uniform sampler2D g_Texture0; // {"hidden":true}
uniform vec4 g_Texture0Resolution;
uniform vec4 g_CameraTransform; // {"material":"transform","label":"Scale, pan X, pan Y, brightness","default":"1 0 0 1"}
varying vec2 v_TexCoord;

void main() {
	float scale = clamp(g_CameraTransform.x, 0.5, 1.0);
	float maxPan = (1.0 - scale) * 0.5;
	vec2 pan = clamp(g_CameraTransform.yz, vec2(-maxPan, -maxPan), vec2(maxPan, maxPan));
	float brightness = clamp(g_CameraTransform.w, 0.75, 1.25);

	if (abs(scale - 1.0) <= 0.00001 && abs(pan.x) <= 0.00001 && abs(pan.y) <= 0.00001 && abs(brightness - 1.0) <= 0.00001) {
		gl_FragColor = texSample2D(g_Texture0, v_TexCoord);
		return;
	}

	vec2 res = max(g_Texture0Resolution.xy, vec2(1.0, 1.0));
	vec2 halfPixel = vec2(0.5, 0.5) / res;

	// Shared padded transform: scale <= 1 and |pan| <= (1 - scale) / 2 guarantees no black edges.
	vec2 uv = (v_TexCoord - vec2(0.5, 0.5)) * scale + vec2(0.5, 0.5) + pan;
	uv = clamp(uv, halfPixel, vec2(1.0, 1.0) - halfPixel);

	vec4 sampleColor = texSample2D(g_Texture0, uv);
	gl_FragColor = vec4(clamp(sampleColor.rgb * brightness, 0.0, 1.0), sampleColor.a);
}
