#if defined(GLES2_RENDERER)
attribute vec2 aPos;
attribute vec2 aUv;

varying vec2 vUv;
#else
layout (location = 0) in vec2 aPos;
layout (location = 1) in vec2 aUv;

out vec2 vUv;
#endif

void main() {
    vUv = aUv;
    gl_Position = vec4(aPos.x, aPos.y, 0.0, 1.0);
}
