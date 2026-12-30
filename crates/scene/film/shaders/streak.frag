in vec2 uv;
layout(location = 0) out vec4 pixel;
uniform sampler2D scene;
uniform vec4 step_; // x: from one sample to the next, z: how much is left after each, w: of all
void main() {
    // Twice, the second time with nine times the step: a line that fades out long before it could end. Light from beyond the edge is black.
    vec3 c = vec3(0.);
    float much = 1.;
    for (int i = 0; i < 5; i++) {
        float x = float(i) * step_.x;
        c += (texture(scene, vec2(uv.x + x, uv.y)).rgb * step(uv.x + x, 1.) + texture(scene, vec2(uv.x - x, uv.y)).rgb * step(0., uv.x - x)) * much;
        much *= step_.z;
    }
    pixel = vec4(c * step_.w, 1.);
}
