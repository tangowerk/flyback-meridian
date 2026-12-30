in vec2 at;
flat in vec3 colour;
layout(location = 0) out vec4 pixel;
void main() {
    float a = max(1. - dot(at, at), 0.);
    // As much as it brings, so much of what is behind it goes: so the sum of two squeezed colours is never more than one can be.
    vec3 c = colour * (a * a);
    float most = 2. * max(c.r, max(c.g, c.b));
    pixel = vec4(squeeze(c), most / (1. + most));
}
