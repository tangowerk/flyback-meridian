in vec2 uv;
layout(location = 0) out vec4 pixel;
uniform sampler2D scene;
uniform vec4 mirror; // one pixel of the source; z: only what is brighter than this
void main() {
    vec2 o = mirror.xy;
    vec3 c = (texture(scene, uv - o).rgb + texture(scene, uv + vec2(o.x, -o.y)).rgb + texture(scene, uv + vec2(-o.x, o.y)).rgb + texture(scene, uv + o).rgb) * .25;
    float b = max(c.r, max(c.g, c.b));
    pixel = vec4(min(c * (max(b - mirror.z, 0.) / max(b, .001)), vec3(30.)), 1.);
}
