#version 310 es
precision highp float;
flat in vec3 colour;
in vec2 haze;
uniform vec3 away, towards; // colours of the haze
out vec4 pixel;
void main() {
    pixel = vec4(mix(colour, mix(away, towards, haze.y), haze.x), 1.);
}
