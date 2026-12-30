in vec2 uv;
flat in float shown;
layout(location = 0) out vec4 pixel;
uniform sampler2D words;
void main() {
    // The letters, and a soft dark around them, so that they can be read before anything.
    float a = texture(words, uv).r, dark = min(textureLod(words, uv, 3.).r * 1.6 + textureLod(words, uv, 2.).r * .5, 1.) * .62;
    pixel = vec4(vec3(.95, .92, .86) * a, a + (1. - a) * dark) * shown;
}
