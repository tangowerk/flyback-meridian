in vec2 uv;
in vec3 ray;
layout(location = 0) out vec4 pixel;
uniform sampler2D scene, noise;
// Clouds to fly through, in small steps between two heights.
void main() {
    const float LOW = 900., HIGH = 1500.;
    vec3 v = normalize(ray);
    float a = (LOW - eye.y) / v.y, b = (HIGH - eye.y) / v.y;
    float from = max(min(a, b), 0.), to = min(max(a, b), min(texture(scene, uv).a, 16000.));
    vec4 sum = vec4(0., 0., 0., 1.);
    if (to > from) {
        float one = (to - from) / float(STEPS), t = from + one * fract(52.98 * fract(dot(gl_FragCoord.xy, vec2(.0671, .00584))));
        float phase = .25 + 2.4 * bend(dot(v, sun.xyz), .6);
        for (int i = 0; i < STEPS; i++) {
            vec3 p = eye.xyz + v * t;
            float h = (p.y - LOW) / (HIGH - LOW);
            float d = texture(noise, p.xz / 7200.).r + (texture(noise, p.xz / 1500. + h * .2).r - .5) * .6 - .62 + h * (1. - h) * .5;
            if (d > 0.) {
                float left = exp(-d * one * .012);
                sum.rgb += (SUN * phase * (.05 + .3 * h) + vec3(.07, .09, .15)) * sum.a * (1. - left);
                sum.a *= left;
            }
            t += one;
        }
    }
    pixel = vec4(sum.rgb, 1. - sum.a);
}
