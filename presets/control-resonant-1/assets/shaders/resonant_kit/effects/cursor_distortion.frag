uniform sampler2D g_Texture0; // {"hidden":true}
uniform vec4 g_Texture0Resolution;
uniform vec4 g_DistortPointer; // {"material":"pointer","label":"Pointer (u,v,energy,aspect)","default":"0.5 0.5 0 1.77778"}
uniform vec4 g_DistortParams; // {"material":"params","label":"Params (strength,radius,direction,0)","default":"0.45 0.18 1 0"}
varying vec2 v_TexCoord;

void main() {
	float eff = clamp(g_DistortParams.x, 0.0, 1.0) * clamp(g_DistortPointer.z, 0.0, 1.0);
	if (eff <= 0.0001) {
		gl_FragColor = texSample2D(g_Texture0, v_TexCoord);
		return;
	}

	vec2 res = max(g_Texture0Resolution.xy, vec2(1.0, 1.0));
	float aspect = res.x / res.y;
	vec2 delta = vec2((v_TexCoord.x - g_DistortPointer.x) * aspect, v_TexCoord.y - g_DistortPointer.y);
	float dist = length(delta);
	float radius = max(g_DistortParams.y, 0.04);
	if (dist <= 0.0001 || dist >= radius) {
		gl_FragColor = texSample2D(g_Texture0, v_TexCoord);
		return;
	}

	float t = 1.0 - dist / radius;
	float falloff = t * t * (3.0 - 2.0 * t);
	float centerRamp = smoothstep(0.0, radius * 0.15, dist);
	vec2 dir = delta / dist;
	float direction = g_DistortParams.z >= 0.0 ? 1.0 : -1.0;
	float amount = direction * eff * 0.065 * falloff * centerRamp;
	vec2 uvOffset = vec2(-dir.x / aspect, -dir.y) * amount;
	vec2 halfPixel = vec2(0.5, 0.5) / res;
	vec2 sampleUv = clamp(v_TexCoord + uvOffset, halfPixel, vec2(1.0, 1.0) - halfPixel);
	gl_FragColor = texSample2D(g_Texture0, sampleUv);
}
