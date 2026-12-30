in vec2 uv;
in vec3 ray;
layout(location = 0) out vec4 pixel;
uniform sampler2D scene, soft, bloom, streak, open;
void main() {
    vec4 all = texture(scene, uv);
    vec3 c = all.rgb;
#ifdef BLUR
    // Where this place was in the picture before; the ship moves with us and stays sharp by itself.
    vec4 q = before * vec4(eye.xyz + normalize(ray) * min(all.a, 20000.), 1.);
    vec2 way = (q.xy / q.w * .5 + .5 - uv) * .5;
    for (int i = 1; i < 6; i++) c += texture(scene, uv + way * (float(i) / 5.)).rgb;
    c /= 6.;
#endif
#ifdef OPEN
    c *= texture(open, uv).r;
#endif
#ifdef SOFT
    vec4 s = texture(soft, uv);
    c = c * (1. - s.a) + s.rgb;
#endif
#ifdef BLOOM
    c += texture(bloom, uv).rgb * .09 + texture(streak, uv).rgb;
#endif
    // Curve of film: Narkowicz' fit of ACES.
    c *= .42;
    c = clamp(c * (2.51 * c + .03) / (c * (2.43 * c + .59) + .14), 0., 1.);
    c = sqrt(c);
    // Noise of about one step against bands.
    c += (fract(52.9829 * fract(dot(gl_FragCoord.xy, vec2(.06711056, .00583715)))) - .5) / 255.;
    pixel = vec4(c, 1.);
}
