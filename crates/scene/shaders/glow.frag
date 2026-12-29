#version 310 es
precision highp float;
// Light around a point: a soft disc, and in it a core whose share of the size is at.z. With alpha it covers what is behind it: dust, clouds.
in vec4 at, colour;
out vec4 pixel;
void main() {
    float r = dot(at.xy, at.xy), soft = max(1. - r, 0.);
    soft *= soft;
    pixel = colour * (soft * soft + clamp((at.z - r) * at.w, 0., 1.));
}
