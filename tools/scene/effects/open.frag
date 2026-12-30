in vec2 uv;
in vec3 ray;
layout(location = 0) out vec4 pixel;
uniform sampler2D scene;
// How much of the sky each place sees: eight neighbours, by the distances in alpha.
void main() {
    float d = texture(scene, uv).a, sum = 0.;
    float turn = fract(52.98 * fract(dot(gl_FragCoord.xy, vec2(.0671, .00584)))) * 6.283, reach = min(6. / d, .06);
    for (int i = 0; i < 8; i++) {
        float a = turn + float(i) * 2.4, r = reach * sqrt((float(i) + .5) / 8.);
        float n = d - texture(scene, uv + vec2(cos(a) * sun.w, sin(a)) * r).a;
        sum += clamp(n * .5 - .03, 0., 1.) / (1. + n * n * .02);
    }
    pixel = vec4(1. - sum / 8.);
}
