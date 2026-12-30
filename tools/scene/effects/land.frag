in vec3 at;
uniform sampler2D facing; // of the ground: x, z, and how open it is to the sky, wetness
uniform sampler2D grass, rock, sand, snow, grass_n, rock_n;
void main() {
    vec3 p = at * vec3(1., mirror.y, 1.), v = normalize(p - eye.xyz);
#ifndef MATERIALS
    pixel = finish(light(vec3(.2, .25, .12), normalize(vec3(.1, 1., .1)), v, .9, 0., 1., 1.), p);
#else
    vec4 g = texture(facing, at.xz / 16384. + .5);
    vec3 n = vec3(g.x * 2. - 1., 0., g.y * 2. - 1.);
    n.y = sqrt(max(1. - dot(n, n), .02));
#if MATERIALS == 1
    vec3 c = texture(grass, at.xz / 23.).rgb;
    vec2 d = texture(grass_n, at.xz / 23.).xy * 2. - 1.;
    n = normalize(n + vec3(d.x, 0., d.y) * .8);
    float rough = .9;
#else
    // Rock from three sides where it is steep, the others from above; each blends where it is higher.
    vec2 flat_ = at.xz / 23.;
    vec4 a = texture(grass, flat_), b = texture(sand, flat_ * 1.7), w = texture(snow, flat_ * .8);
#if MATERIALS == 3
    vec3 k = pow(abs(n), vec3(4.));
    k /= k.x + k.y + k.z;
    vec3 q = at / 31.;
    vec4 r = texture(rock, q.zy) * k.x + texture(rock, q.xz) * k.y + texture(rock, q.xy) * k.z;
    vec2 rn = (texture(rock_n, q.zy).xy * k.x + texture(rock_n, q.xz).xy * k.y + texture(rock_n, q.xy).xy * k.z) * 2. - 1.;
#else
    vec4 r = texture(rock, at.xz / 31.);
    vec2 rn = texture(rock_n, at.xz / 31.).xy * 2. - 1.;
#endif
    // The same once more, much larger: no pattern far away.
    float wide = texture(rock, at.xz / 611.).g, more = texture(grass, at.xz / 420.).g;
    float steep = smoothstep(.10, .26, 1. - n.y + (wide - .4) * .22);
    float beach = 1. - smoothstep(3., 16., at.y + (wide - .4) * 14.), white = smoothstep(640., 860., at.y + (wide - .4) * 420.) * smoothstep(.62, .80, n.y);
    vec2 gn = texture(grass_n, flat_).xy * 2. - 1.;
    vec3 c = mix(a.rgb * (.55 + more), b.rgb, beach);
    c = mix(c, r.rgb * (.5 + wide * 1.1), steep);
    c = mix(c, w.rgb, white);
    vec2 d = mix(gn * .7, rn * 1.1, steep) * (1. - white * .7);
    n = normalize(n + vec3(d.x, 0., d.y));
    float rough = mix(mix(.92, .75, steep), .55, white);
#endif
    float s = g.w;
#ifdef SHADOW
    s = min(s, shadow(at + n * 1.5));
#endif
    pixel = finish(light(c, n, v, rough, 0., g.z, s), p);
#endif
}
