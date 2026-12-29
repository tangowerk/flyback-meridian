#version 310 es
precision highp float;
// at: direction of the view, y is up. Below the horizon it is the same again upside down, for water to mirror.
in vec4 at, colour;
uniform vec4 sun; // direction, and how much light is around it
uniform vec3 zenith, away, towards;
out vec4 pixel;
void main() {
    vec3 view = normalize(vec3(at.x, abs(at.y), at.z));
    float to = max(dot(view, sun.xyz), 0.), low = 1. - view.y;
    to *= to;
    low *= low;
    vec3 c = mix(zenith, mix(away, towards, to * to), low * low);
    float glow = to * to;
    glow *= glow;
    glow *= glow;
    glow *= glow;
    pixel = vec4(c + towards * (glow * glow * sun.w) + colour.rgb, 1.);
}
