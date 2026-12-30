in vec3 ray;
in vec2 uv;
layout(location = 0) out vec4 pixel;
uniform sampler2D table, noise;
uniform vec4 mirror;
void main() {
    vec3 v = normalize(ray * vec3(1., mirror.y, 1.));
    v.y = abs(v.y);
    float mu = dot(v, sun.xyz);
#if HAZE == 2
    vec3 c = (textureLod(table, vec2(mu * .5 + .5, 1.), 0.).rgb * (1. - .75 * sqrt(v.y)) + vec3(.03, .07, .17) * (.3 + v.y)) * SKY;
#else
    vec3 c = sky(v);
#endif
    c += SUN * (smoothstep(.99950, .99985, mu) * 16.);
#ifdef LAYERS
    // Clouds in layers, the lowest last; each asks how thick it is a little nearer to the sun.
    for (int i = LAYERS; i > 0; i--) {
        float up = 1500. + float(i) * 380. - eye.y, far = up / max(v.y, .012);
        vec2 p = (eye.xz + v.xz * far) / 14000. + float(i) * .37;
        float a = texture(noise, p + eye.w * .0006).r + (texture(noise, p * 4.7).r - .5) * .5;
        float thick = smoothstep(.50, .82, a) * exp(-far * .000035) * .85;
        float b = texture(noise, p + sun.xz * .02).r;
        c = mix(c, SUN * (.02 + .16 * exp(-max(b - .35, 0.) * 5.)) * (.45 + 3. * bend(mu, .6)) + vec3(.07, .09, .16) * SKY, thick);
    }
#endif
#ifdef LDR
    c = sqrt(clamp(c * .45, 0., 1.));
#endif
    pixel = vec4(c, 60000.);
}
