in vec2 uv;
layout(location = 0) out vec4 pixel;
uniform sampler2D scene;
uniform vec4 step_; // one pixel of the source; z: only what is brighter than this; w: 1 if it is the picture itself
void main() {
    vec2 o = step_.xy;
    vec3 c = (texture(scene, uv - o).rgb + texture(scene, uv + vec2(o.x, -o.y)).rgb + texture(scene, uv + vec2(-o.x, o.y)).rgb + texture(scene, uv + o).rgb) * .25;
    c = mix(c, open_(c), step_.w);
    float b = max(c.r, max(c.g, c.b));
    pixel = vec4(min(c * (max(b - step_.z, 0.) / max(b, .001)), vec3(30.)), 1.);
}
