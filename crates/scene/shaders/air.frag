#version 310 es
precision highp float;
// Air of a planet around its edge, which is at 1 of at.xy: outside it gets thinner by at.z, inside by at.w.
in vec4 at, colour;
out vec4 pixel;
void main() {
    float r = length(at.xy) - 1.;
    float thick = exp2(r > 0. ? -r * at.z : r * at.w) * colour.a;
    pixel = vec4(colour.rgb * thick, thick * .6);
}
