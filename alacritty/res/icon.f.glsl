#if defined(GLES2_RENDERER)
precision mediump float;
varying vec2 vUv;
uniform sampler2D uIconTex;
uniform vec4 uColor;
#define FRAG_COLOR gl_FragColor
#define TEX_SAMPLE texture2D
#else
in vec2 vUv;
out vec4 FragColor;
uniform sampler2D uIconTex;
uniform vec4 uColor;
#define FRAG_COLOR FragColor
#define TEX_SAMPLE texture
#endif

void main() {
    vec4 texel = TEX_SAMPLE(uIconTex, vUv);
    FRAG_COLOR = vec4(uColor.rgb, texel.a * uColor.a);
}
