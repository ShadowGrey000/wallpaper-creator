uniform sampler2D g_Texture0; // {"hidden":true}
uniform vec3 g_Base; // {"material":"base","default":"0 0 0"}
uniform float g_Mix; // {"material":"artmix","default":0.5,"range":[0,1]}
varying vec2 v_TexCoord;

void main() {
    vec3 source = texSample2D(g_Texture0, v_TexCoord).rgb;
    gl_FragColor = vec4(mix(source, g_Base, g_Mix), 1.0);
}
