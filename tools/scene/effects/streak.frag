in vec2 uv;
layout(location = 0) out vec4 pixel;
uniform sampler2D scene;
uniform vec4 mirror;
void main() {
    vec3 c = vec3(0.);
    for (int i = -4; i <= 4; i++) c += texture(scene, uv + vec2(float(i) * mirror.x * 1.8, 0.)).rgb * exp(-abs(float(i)) * .35);
    pixel = vec4(c * vec3(.03, .05, .10), 1.);
}
