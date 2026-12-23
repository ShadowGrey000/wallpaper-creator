uniform sampler2D g_Texture0; // {"hidden":true}
uniform vec4 g_Texture0Resolution;
uniform vec4 g_FlipState; // {"material":"flipstate","label":"Mode, fold, shade, opacity","default":"0 1 1 0.95"}
uniform vec3 g_CardColor; // {"material":"cardcolor","label":"Flip card color","type":"color","default":"0.08 0.09 0.11"}
varying vec2 v_TexCoord;

float cardMask(vec2 uv) {
	vec2 centered = abs(uv - vec2(0.5, 0.5)) * 2.0;
	vec2 box = max(centered - vec2(0.84, 0.84), vec2(0.0, 0.0));
	float corner = length(box);
	return 1.0 - smoothstep(0.14, 0.16, corner);
}

vec4 composeCard(vec2 sampleUv, float shade, float opacity) {
	float body = cardMask(sampleUv);
	if (body <= 0.001) return vec4(0.0, 0.0, 0.0, 0.0);

	float resY = max(g_Texture0Resolution.y, 1.0);
	float seamHalf = 1.0 / resY;
	float seam = smoothstep(0.0, seamHalf * 1.4, abs(sampleUv.y - 0.5));
	float halfTone = sampleUv.y < 0.5 ? 1.06 : 0.94;
	vec3 bg = g_CardColor * halfTone * shade * mix(0.2, 1.0, seam);

	vec4 glyph = texSample2D(g_Texture0, clamp(sampleUv, vec2(0.0, 0.0), vec2(1.0, 1.0)));
	vec3 rgb = mix(bg, glyph.rgb * shade * mix(0.35, 1.0, seam), glyph.a);
	return vec4(rgb, body * opacity);
}

void main() {
	float mode = g_FlipState.x;
	float fold = max(g_FlipState.y, 0.001);
	float shade = g_FlipState.z;
	float opacity = g_FlipState.w;

	if (opacity <= 0.001) {
		gl_FragColor = vec4(0.0, 0.0, 0.0, 0.0);
		return;
	}

	// Mode 0: Idle full card
	if (mode < 0.5) {
		gl_FragColor = composeCard(v_TexCoord, 1.0, opacity);
		return;
	}

	// Mode 1: Back upper half (phase 1, new digit revealed behind falling upper flap)
	if (mode < 1.5) {
		if (v_TexCoord.y >= 0.5) {
			gl_FragColor = vec4(0.0, 0.0, 0.0, 0.0);
			return;
		}
		gl_FragColor = composeCard(v_TexCoord, shade, opacity);
		return;
	}

	// Mode 2: Front lower static + falling upper flap (phase 1, old digit)
	if (mode < 2.5) {
		if (v_TexCoord.y > 0.5) {
			gl_FragColor = composeCard(v_TexCoord, 1.0, opacity);
			return;
		}
		float localY = (0.5 - v_TexCoord.y) / fold;
		if (localY <= 0.5) {
			gl_FragColor = composeCard(vec2(v_TexCoord.x, 0.5 - localY), shade, opacity);
			return;
		}
		gl_FragColor = vec4(0.0, 0.0, 0.0, 0.0);
		return;
	}

	// Mode 3: Back lower half (phase 2, old digit covered by unfolding lower flap)
	if (mode < 3.5) {
		if (v_TexCoord.y <= 0.5) {
			gl_FragColor = vec4(0.0, 0.0, 0.0, 0.0);
			return;
		}
		gl_FragColor = composeCard(v_TexCoord, shade, opacity);
		return;
	}

	// Mode 4: Front upper static + unfolding lower flap (phase 2, new digit)
	if (v_TexCoord.y < 0.5) {
		gl_FragColor = composeCard(v_TexCoord, 1.0, opacity);
		return;
	}
	float localY = (v_TexCoord.y - 0.5) / fold;
	if (localY <= 0.5) {
		gl_FragColor = composeCard(vec2(v_TexCoord.x, 0.5 + localY), shade, opacity);
		return;
	}
	gl_FragColor = vec4(0.0, 0.0, 0.0, 0.0);
}
