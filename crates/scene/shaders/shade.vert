#version 310 es
// A mesh flattened along the light onto the ground: the rows do that (src/frame.rs).
layout(location = 0) in vec3 place;
uniform vec4 to_x, to_y, to_w;
uniform vec2 more; // depth, and how dark it is
flat out float dark;
void main() {
    vec4 p = vec4(place, 1.);
    gl_Position = vec4(dot(to_x, p), dot(to_y, p), more.x, dot(to_w, p));
    dark = more.y;
}
