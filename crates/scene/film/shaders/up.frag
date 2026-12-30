in vec2 uv;
layout(location = 0) out vec4 pixel;
uniform sampler2D scene, bloom; // the next smaller one, and this size on the way down
uniform vec4 step_;
void main() {
    vec2 o = step_.xy;
    vec3 c = (texture(scene, uv - o * .5).rgb + texture(scene, uv + vec2(o.x, -o.y) * .5).rgb + texture(scene, uv + vec2(-o.x, o.y) * .5).rgb + texture(scene, uv + o * .5).rgb) * .17
        + (texture(scene, uv + vec2(o.x, 0.) * 1.5).rgb + texture(scene, uv - vec2(o.x, 0.) * 1.5).rgb + texture(scene, uv + vec2(0., o.y) * 1.5).rgb + texture(scene, uv - vec2(0., o.y) * 1.5).rgb) * .08;
    pixel = vec4(c * step_.z + texture(bloom, uv).rgb, 1.);
}
