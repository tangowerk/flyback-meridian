#version 310 es
// Quads of light: the CPU has done everything.
layout(location = 0) in vec4 clip;
layout(location = 1) in vec4 place;
layout(location = 2) in vec4 paint;
out vec4 at, colour;
void main() {
    gl_Position = clip;
    at = place;
    colour = paint;
}
