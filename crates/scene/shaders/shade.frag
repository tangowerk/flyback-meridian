#version 310 es
precision highp float;
flat in float dark;
out vec4 pixel;
void main() {
    pixel = vec4(0., 0., 0., dark);
}
