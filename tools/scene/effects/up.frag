in vec2 uv;
layout(location = 0) out vec4 pixel;
uniform sampler2D scene;
uniform vec4 mirror; // one pixel of the source
void main() {
    vec2 o = mirror.xy;
    vec3 c = (texture(scene, uv - o * .5).rgb + texture(scene, uv + vec2(o.x, -o.y) * .5).rgb + texture(scene, uv + vec2(-o.x, o.y) * .5).rgb + texture(scene, uv + o * .5).rgb) * .17
        + (texture(scene, uv + vec2(o.x, 0.) * 1.5).rgb + texture(scene, uv - vec2(o.x, 0.) * 1.5).rgb + texture(scene, uv + vec2(0., o.y) * 1.5).rgb + texture(scene, uv - vec2(0., o.y) * 1.5).rgb) * .08;
    pixel = vec4(c, 1.);
}
