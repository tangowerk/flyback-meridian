layout(location = 0) out vec4 pixel;
uniform vec4 mirror;
uniform mediump sampler2DShadow near_shadow, far_shadow;
uniform sampler2D table;
uniform samplerCube around;

float shadow(vec3 p) {
#ifdef SHADOW
    vec3 s = (shade[0] * vec4(p, 1.)).xyz;
    bool close = all(lessThan(abs(s - .5), vec3(.49)));
    if (!close) s = (shade[1] * vec4(p, 1.)).xyz;
    const float D = 1. / 1024.;
#if SHADOW == 1
    return close ? textureLod(near_shadow, s, 0.) : textureLod(far_shadow, s, 0.);
#else
    float a = 0.;
    for (int i = 0; i < SHADOW; i++) {
#if SHADOW == 4
        vec3 o = vec3(float(i & 1) * 2. - 1., float(i >> 1) * 2. - 1., 0.) * (.8 * D);
#else
        vec3 o = vec3(float(i % 3) - 1., float(i / 3) - 1., 0.) * (1.3 * D);
#endif
        a += close ? textureLod(near_shadow, s + o, 0.) : textureLod(far_shadow, s + o, 0.);
    }
    return a / float(SHADOW);
#endif
#else
    return 1.;
#endif
}

// GGX as Karis simplified it for phones, and light of the sky from a small cube whose levels get rougher.
vec3 light(vec3 base, vec3 n, vec3 v, float rough, float metal, float open, float s) {
    vec3 f0 = mix(vec3(.04), base, metal), dull = base * (1. - metal);
    float nl = max(dot(n, sun.xyz), 0.), nv = max(-dot(n, v), .001);
#ifdef PLAIN_LIGHT
    return dull * (SUN * nl * s * .3183 + vec3(.26, .34, .55) * (n.y * .4 + .6) * open * .6);
#else
    vec3 h = normalize(sun.xyz - v);
    float nh = max(dot(n, h), 0.), lh = max(dot(sun.xyz, h), 0.), a = rough * rough, d = nh * nh * (a * a - 1.) + 1.;
    float shine = a * a / (d * d * max(lh * lh, .1) * (rough * 4. + 2.)) * .3183;
    // How much of the surroundings is mirrored at this angle.
    vec4 r = rough * vec4(-1., -.0275, -.572, .022) + vec4(1., .0425, 1.04, -.04);
    float a4 = min(r.x * r.x, exp2(-9.28 * nv)) * r.x + r.y;
    vec2 ab = vec2(-1.04, 1.04) * a4 + r.zw;
    vec3 env = textureLod(around, reflect(v, n), rough * 5.).rgb * SKY * (f0 * ab.x + ab.y);
    vec3 sky_ = textureLod(around, n, 5.).rgb * SKY;
    return (dull * .3183 + f0 * shine * 3.) * SUN * (nl * s) + (dull * sky_ + env) * open;
#endif
}

vec4 finish(vec3 c, vec3 p) {
    vec3 v = p - eye.xyz;
    float far = length(v);
    v /= far;
#if HAZE == 1
    vec4 t = air(v, far);
    c = c * t.a + t.rgb;
#elif HAZE == 2
    vec4 t = textureLod(table, vec2(dot(v, sun.xyz) * .5 + .5, sqrt(far * (1. / 24000.))), 0.);
    c = c * t.a + t.rgb * SKY;
#endif
#ifdef LDR
    c = sqrt(clamp(c * .45, 0., 1.));
#endif
    return vec4(c, far);
}
