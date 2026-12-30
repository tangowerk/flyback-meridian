in vec2 at;
flat in vec3 colour;
layout(location = 0) out vec4 pixel;
void main() {
    float a = max(1. - dot(at, at), 0.);
    pixel = vec4(squeeze(colour * (a * a)), 0.);
}
