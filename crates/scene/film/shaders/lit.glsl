layout(location = 0) out vec4 pixel;
uniform sampler2DShadow near_shadow, far_shadow;
uniform sampler2D table;
uniform samplerCube around;

float ship_shadow(vec3 p) {
    vec3 s = (near_map * vec4(p, 1.)).xyz;
    if (any(greaterThan(abs(s - .5), vec3(.49)))) return 1.;
    float a = 0.;
    for (int i = 0; i < 4; i++) a += textureLod(near_shadow, s + vec3(float(i & 1) - .5, float(i >> 1) - .5, 0.) * (1.7 / 512.), 0.);
    return a * .25;
}
float still_shadow(vec3 p) {
    vec3 s = (far_map * vec4(p, 1.)).xyz;
    return any(greaterThan(abs(s - .5), vec3(.49))) ? 1. : textureLod(far_shadow, s, 0.);
}

// GGX as Karis simplified it for phones, and light of the sky from a small cube whose levels get rougher.
vec3 light(vec3 base, vec3 n, vec3 v, float rough, float metal, float open, float s) {
    vec3 f0 = mix(vec3(.04), base, metal), dull = base * (1. - metal);
    float nl = max(dot(n, to_sun.xyz), 0.), nv = max(-dot(n, v), .001);
    vec3 h = normalize(to_sun.xyz - v);
    float nh = max(dot(n, h), 0.), lh = max(dot(to_sun.xyz, h), 0.), a = rough * rough, d = nh * nh * (a * a - 1.) + 1.;
    float shine = a * a / (d * d * max(lh * lh, .1) * (rough * 4. + 2.)) / PI;
    vec4 r = rough * vec4(-1., -.0275, -.572, .022) + vec4(1., .0425, 1.04, -.04);
    float a4 = min(r.x * r.x, exp2(-9.28 * nv)) * r.x + r.y;
    vec2 ab = vec2(-1.04, 1.04) * a4 + r.zw;
    vec3 env = textureLod(around, reflect(v, n), rough * 5.).rgb * (f0 * ab.x + ab.y);
    return (dull / PI + f0 * shine * 3.) * sun.rgb * (nl * s) + (dull * textureLod(around, n, 5.).rgb + env) * (open * sky.w);
}

// Through the air to the eye. In alpha how far it is, for all that comes after.
vec4 finish(vec3 c, vec3 p) {
    vec3 v = p - eye.xyz;
    float far = length(v);
    vec4 t = textureLod(table, vec2(dot(v / far, to_sun.xyz) * .5 + .5, sqrt(far * (1. / 24000.))), 0.);
    return vec4(squeeze(c * t.a + t.rgb * sky.w), far);
}
