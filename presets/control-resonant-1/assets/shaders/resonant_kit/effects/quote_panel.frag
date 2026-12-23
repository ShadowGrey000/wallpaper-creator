uniform sampler2D g_Texture0; // {"hidden":true}
uniform vec4 g_PanelRect; // {"material":"panelrect","label":"Width, height, radius, softness","default":"400 120 12 1.5"}
uniform vec3 g_PanelColor; // {"material":"panelcolor","label":"Panel color","type":"color","default":"0.05 0.08 0.12"}
uniform float g_PanelOpacity; // {"material":"panelopacity","label":"Panel opacity","default":0.65,"range":[0,1]}
varying vec2 v_TexCoord;

void main() {
	vec2 size = max(g_PanelRect.xy, vec2(2.0, 2.0));
	vec2 halfSize = size * 0.5;
	float radius = clamp(g_PanelRect.z, 0.0, min(halfSize.x, halfSize.y));
	float aa = max(g_PanelRect.w, 1.0);
	vec2 pos = (v_TexCoord - vec2(0.5, 0.5)) * size;
	vec2 q = abs(pos) - (halfSize - vec2(radius, radius));
	float dist = length(max(q, vec2(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - radius;
	float mask = 1.0 - smoothstep(-aa * 0.5, aa * 0.5, dist);
	vec4 base = texSample2D(g_Texture0, v_TexCoord);
	float alpha = clamp(mask * g_PanelOpacity * base.a, 0.0, 1.0);
	gl_FragColor = vec4(g_PanelColor, alpha);
}
