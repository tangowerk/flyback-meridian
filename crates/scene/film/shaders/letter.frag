in vec2 uv;
flat in vec3 shown;
layout(location = 0) out vec4 pixel;
uniform sampler2D words;
void main() {
    // The letters, and a soft dark around them, so that they can be read before anything.
    float a = texture(words, uv).r, near = textureLod(words, uv, 2.).r, wide = textureLod(words, uv, 3.).r, dark = min(wide * 1.6 + near * .5, 1.) * .62;
    // Letters of light: a warm glow instead of the dark.
    vec3 shine = vec3(1., .78, .5) * (near * .35 + wide * .5) * shown.y;
    pixel = vec4(vec3(.95, .92, .86) * a + shine * (1. - a), a + (1. - a) * dark * (1. - shown.y)) * shown.x;
    if (shown.z > 0.) pixel = vec4(0., 0., 0., a * shown.z * shown.x);
}
