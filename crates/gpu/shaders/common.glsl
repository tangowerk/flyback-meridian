#version 310 es
// Before every effect. What the uniforms mean and how the controls become them: src/effect.rs.
precision highp float;
uniform sampler2D picture;
// Width and height of the picture in its own pixels; how much wider and higher the screen is than the picture.
uniform vec4 frame;
// Bend, lines, glow, mask.
uniform vec4 amount;
// Light, sharpness.
uniform vec2 more;
in vec2 uv;
out vec4 colour;

// As in src/tiles.rs. The black border keeps what lies outside from being the last pixel, repeated.
const vec2 SIZE = vec2(768., 576.);
const float BORDER = 4.;

// About linear light.
vec3 at(vec2 p) {
    vec3 c = texture(picture, (p + BORDER) / SIZE).rgb;
    return c * c;
}

// From -1 to 1 inside the picture.
vec2 place() {
    return (uv * 2. - 1.) * frame.zw;
}

vec2 bent(vec2 q) {
    return q * (1. + amount.x * vec2(1., 1.5) * q.yx * q.yx);
}

// In pixels of the picture.
vec2 pixel(vec2 q) {
    return (q * .5 + .5) * frame.xy;
}

// The place in the middle of a pixel, and towards its neighbour only near the edge.
float sharp(float middle, float off, float by) {
    return middle + clamp(off * by, -.5, .5);
}

// Two lines of the tube light each point; a bright one is wider.
vec3 beam(vec3 a, vec3 b, float off) {
    float y = abs(off), far = 1. - y;
    vec3 near = a * exp(mix(vec3(-9.), vec3(-4.), a) * y * y) + b * exp(mix(vec3(-9.), vec3(-4.), b) * far * far);
    return mix(mix(a, b, y), near, amount.y);
}

// Black outside, with a soft edge.
float inside(vec2 q) {
    vec2 e = 1. - smoothstep(vec2(.99), vec2(1.), abs(q));
    return e.x * e.y;
}
