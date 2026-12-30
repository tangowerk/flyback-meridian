in vec3 ray;
layout(location = 0) out vec4 pixel;
uniform sampler2D table, noise;
uniform vec4 zenith; // colour straight up; w: how much cloud
void main() {
    vec3 v = normalize(ray * vec3(1., turned.y, 1.));
    v.y = abs(v.y);
    float mu = dot(v, to_sun.xyz), high = sqrt(v.y);
    vec3 c = (textureLod(table, vec2(mu * .5 + .5, 1.), 0.).rgb * (1. - .8 * high) + zenith.rgb * (.25 + high)) * sky.w;
    c += sun.rgb * (smoothstep(.99950, .99985, mu) * 16.);
    // Two layers of cloud, the lower one last; each asks how thick it is a little nearer to the sun.
    for (int i = 2; i > 0; i--) {
        float far = (1500. + float(i) * 380. - eye.y) / max(v.y, .012);
        vec2 p = (eye.xz + v.xz * far) / 14000. + float(i) * .37;
        float a = texture(noise, p + eye.w * .0006).r + (texture(noise, p * 4.7).r - .5) * .5;
        float thick = smoothstep(.50, .82, a) * exp(-far * .000035) * zenith.w, b = texture(noise, p + to_sun.xz * .02).r;
        c = mix(c, sun.rgb * ((.03 + .2 * exp(-max(b - .35, 0.) * 5.)) * (.35 + 3. * bend(mu, .6))) + sky.rgb * (.3 * sky.w), thick);
    }
    pixel = vec4(squeeze(c), 60000.);
}
