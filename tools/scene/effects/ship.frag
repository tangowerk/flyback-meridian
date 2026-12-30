in vec3 at, n;
in vec4 t;
in vec2 uv;
uniform sampler2D base, bump, stuff, shine;
void main() {
    vec3 v = normalize(at - eye.xyz), m = normalize(n);
#ifndef MATERIALS
    pixel = finish(light(vec3(.6), m, v, .4, 0., 1., 1.), at);
#else
    vec2 d = texture(bump, uv).xy * 2. - 1.;
    vec3 s = normalize(t.xyz - m * dot(t.xyz, m)), b = cross(m, s) * t.w;
    vec3 k = texture(stuff, uv).rgb; // open, rough, metal
    m = normalize(m * sqrt(max(1. - dot(d, d), 0.)) + s * d.x + b * d.y);
    vec3 c = light(texture(base, uv).rgb, m, v, k.g, k.b, k.r, shadow(at + m * .15)) + texture(shine, uv).rgb * 14.;
    pixel = finish(c, at);
#endif
}
