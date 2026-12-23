// [COMBO] {"combo":"BURST_PARTICLE","default":0}

uniform mat4 g_ModelViewProjectionMatrix;

attribute vec3 a_Position;
attribute vec2 a_TexCoord;
#if BURST_PARTICLE
attribute vec4 a_Color;
varying vec4 v_Color;
#endif
varying vec2 v_TexCoord;

void main() {
	gl_Position = mul(vec4(a_Position, 1.0), g_ModelViewProjectionMatrix);
	v_TexCoord = a_TexCoord;
#if BURST_PARTICLE
	v_Color = a_Color;
#endif
}
