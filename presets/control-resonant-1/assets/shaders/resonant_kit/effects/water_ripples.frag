uniform sampler2D g_Texture0; // {"hidden":true}
uniform vec4 g_Texture0Resolution;
uniform float g_Time;
uniform float g_WaterStrength; // {"material":"strength","label":"Ripple strength","default":0.35,"range":[0,1]}
uniform float g_WaterRadius; // {"material":"radius","label":"Ripple radius","default":0.28,"range":[0.05,0.8]}
uniform float g_WaterDecay; // {"material":"decay","label":"Ripple decay","default":1.6,"range":[0.3,5]}
uniform float g_WaterPeriodic; // {"material":"periodic","label":"Periodic interval","default":2.2,"range":[0,8]}
uniform vec4 g_WaterMask; // {"material":"mask","label":"Water mask (l,t,r,b)","default":"0 0.55 1 1"}
uniform float g_WaterFeather; // {"material":"feather","label":"Mask feather","default":0.06,"range":[0,0.25]}
uniform vec4 g_Wave0; // {"material":"wave0","label":"Click wave 0","default":"0 0 0 0"}
uniform vec4 g_Wave1; // {"material":"wave1","label":"Click wave 1","default":"0 0 0 0"}
uniform vec4 g_Wave2; // {"material":"wave2","label":"Click wave 2","default":"0 0 0 0"}
uniform vec4 g_Wave3; // {"material":"wave3","label":"Click wave 3","default":"0 0 0 0"}
varying vec2 v_TexCoord;

float hash11(float p) {
	p = fract(p * 0.1031);
	p *= p + 33.33;
	p *= p + p;
	return fract(p);
}

float maskWeight(vec2 uv, vec4 bounds, float feather) {
	float minX = min(bounds.x, bounds.z);
	float maxX = max(bounds.x, bounds.z);
	float minY = min(bounds.y, bounds.w);
	float maxY = max(bounds.y, bounds.w);
	if (maxX <= minX || maxY <= minY) return 0.0;

	if (feather <= 0.0001) {
		return step(minX, uv.x) * step(uv.x, maxX) * step(minY, uv.y) * step(uv.y, maxY);
	}
	float halfW = (maxX - minX) * 0.5;
	float halfH = (maxY - minY) * 0.5;
	float fx = min(feather, halfW);
	float fy = min(feather, halfH);
	float left = smoothstep(minX, minX + fx, uv.x);
	float right = 1.0 - smoothstep(maxX - fx, maxX, uv.x);
	float top = smoothstep(minY, minY + fy, uv.y);
	float bottom = 1.0 - smoothstep(maxY - fy, maxY, uv.y);
	return clamp(left * right * top * bottom, 0.0, 1.0);
}

vec2 rippleOffset(vec2 uv, vec2 center, float age, float decay, float radius, float aspect) {
	if (age < 0.0 || age >= decay) return vec2(0.0, 0.0);
	float life = age / max(decay, 0.1);
	vec2 delta = vec2((uv.x - center.x) * aspect, uv.y - center.y);
	float dist = length(delta);
	float maxR = max(radius, 0.05);
	if (dist <= 0.0001 || dist > maxR) return vec2(0.0, 0.0);

	float front = life * maxR;
	float band = max(0.025, maxR * 0.22);
	float ringDist = dist - front;
	float envelope = exp(-(ringDist * ringDist) / (band * band));
	float fade = (1.0 - life) * (1.0 - life);
	float wave = sin(ringDist * 48.0 / max(maxR, 0.12)) * envelope * fade;
	vec2 dir = delta / dist;
	return vec2(dir.x / max(aspect, 0.001), dir.y) * wave;
}

void main() {
	if (g_WaterStrength <= 0.0001) {
		gl_FragColor = texSample2D(g_Texture0, v_TexCoord);
		return;
	}

	float mask = maskWeight(v_TexCoord, g_WaterMask, g_WaterFeather);
	if (mask <= 0.0001) {
		gl_FragColor = texSample2D(g_Texture0, v_TexCoord);
		return;
	}

	float aspect = max(g_Texture0Resolution.x, 1.0) / max(g_Texture0Resolution.y, 1.0);
	float decay = max(g_WaterDecay, 0.1);
	vec2 total = vec2(0.0, 0.0);

	if (g_Wave0.w > 0.5) total += rippleOffset(v_TexCoord, g_Wave0.xy, g_Wave0.z, decay, g_WaterRadius, aspect);
	if (g_Wave1.w > 0.5) total += rippleOffset(v_TexCoord, g_Wave1.xy, g_Wave1.z, decay, g_WaterRadius, aspect);
	if (g_Wave2.w > 0.5) total += rippleOffset(v_TexCoord, g_Wave2.xy, g_Wave2.z, decay, g_WaterRadius, aspect);
	if (g_Wave3.w > 0.5) total += rippleOffset(v_TexCoord, g_Wave3.xy, g_Wave3.z, decay, g_WaterRadius, aspect);

	if (g_WaterPeriodic > 0.001) {
		float minX = min(g_WaterMask.x, g_WaterMask.z);
		float maxX = max(g_WaterMask.x, g_WaterMask.z);
		float minY = min(g_WaterMask.y, g_WaterMask.w);
		float maxY = max(g_WaterMask.y, g_WaterMask.w);
		float interval = max(g_WaterPeriodic, 0.4);
		for (int i = 0; i < 3; i++) {
			float fi = float(i);
			float shifted = g_Time + fi * (interval * 0.37);
			float cycle = floor(shifted / interval);
			float age = shifted - cycle * interval;
			float rx = mix(minX, maxX, 0.1 + 0.8 * hash11(cycle * 3.1 + fi * 17.7));
			float ry = mix(minY, maxY, 0.1 + 0.8 * hash11(cycle * 7.3 + fi * 31.3 + 4.9));
			total += rippleOffset(v_TexCoord, vec2(rx, ry), age, decay, g_WaterRadius, aspect) * 0.85;
		}
	}

	vec2 halfPixel = 0.5 / max(g_Texture0Resolution.xy, vec2(1.0, 1.0));
	vec2 sampleUv = clamp(v_TexCoord + total * g_WaterStrength * 0.045 * mask, halfPixel, vec2(1.0, 1.0) - halfPixel);
	vec4 color = texSample2D(g_Texture0, sampleUv);
	float sheen = clamp(length(total) * g_WaterStrength * 0.08 * mask, 0.0, 0.14);
	gl_FragColor = vec4(clamp(color.rgb + vec3(sheen, sheen, sheen), 0.0, 1.0), color.a);
}
