in vec3 at;
uniform sampler2D baked, baked_night, fine_night;
#if defined FINE || defined EDGE
uniform sampler2D fine;
uniform vec4 finer; // its corner, 1 / side; w: 1 / metres from one picture to the other, by the side
#endif
#ifdef NEAR
uniform sampler2D facing, mask, near0, near1, near2, near3, noise;
uniform vec4 repeat; // 1 / metres of the four materials
uniform vec4 fade;   // from where to where the materials end

// Twice, the second time turned and larger, mixed by a slow noise: then nothing repeats that one could see.
vec4 grain(sampler2D t, float k, float m) {
    vec2 p = at.xz * k;
    vec4 a = texture(t, p), b = texture(t, mat2(.7986, .6018, -.6018, .7986) * p * .2128);
    b.yz = (mat2(.7986, -.6018, .6018, .7986) * (b.yz - .5)) + .5;
    return mix(a, b, m);
}
#endif
void main() {
    vec2 where = at.xz * (1. / 16384.) + .5;
#ifdef FINE
    vec3 c = texture(fine, (at.xz - finer.xy) * finer.z).rgb * 4.;
#else
    vec3 c = texture(baked, where).rgb * 4.;
#endif
#ifdef EDGE
    vec2 f = (at.xz - finer.xy) * finer.z, e = min(f, 1. - f);
    c = mix(c, texture(fine, f).rgb * 4., clamp(min(e.x, e.y) * finer.w, 0., 1.));
#endif
#ifdef NIGHTFALL
#ifdef FINE
    vec3 dark = texture(fine_night, (at.xz - finer.xy) * finer.z).rgb;
#else
    vec3 dark = texture(baked_night, where).rgb;
#endif
#ifdef EDGE
    dark = mix(dark, texture(fine_night, f).rgb, clamp(min(e.x, e.y) * finer.w, 0., 1.));
#endif
    // Eyes see no green by the moon; the lamps' yellow stays.
    dark.g = min(dark.g, (dark.r + dark.b) * .52);
    c = mix(c, dark, sun.w);
#endif
#ifdef NEAR
    vec3 v = at - eye.xyz;
    float much = clamp((fade.y - length(v)) * fade.x, 0., 1.), m = smoothstep(.3, .7, texture(noise, at.xz * .0031).r);
    vec4 w = texture(mask, where), g = texture(facing, where);
    w.a = max(1. - w.r - w.g - w.b, 0.);
    vec4 d = grain(near0, repeat.x, m) * w.a + grain(near1, repeat.y, m) * w.r + grain(near2, repeat.z, m) * w.g + grain(near3, repeat.w, m) * w.b;
    // Slopes turn some of the ground to the sun and some away from it.
    vec2 n = (d.yz * 2. - 1.) * 1.3;
    float side = 1. + dot(n, to_sun.xz) / max(to_sun.y + dot((g.xy * 2. - 1.), to_sun.xz), .2) * g.a * .55;
    vec3 warm = 1. + (d.a - .5) * vec3(.7, .1, -.6);
    c *= mix(vec3(1.), warm * (d.r * 2.) * clamp(side, .25, 2.2), much);
#endif
    c *= .3 + .7 * ship_shadow(at);
    pixel = finish(c, at * vec3(1., turned.y, 1.));
}
