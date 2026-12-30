in vec3 at, own, n;
in vec2 uv;
flat in vec4 tint;
flat in vec3 side;
uniform sampler2D atlas, glow, facing;
uniform vec4 burn; // x: how bright the windows are
void main() {
    vec3 p = at * vec3(1., turned.y, 1.), v = normalize(p - eye.xyz), c = texture(atlas, uv).rgb * tint.rgb * 2.;
    // Shadow of what stands around, from the painted ground: it reaches some way up.
    float s = mix(texture(facing, at.xz / 16384. + .5 + to_sun.xz * vec2(9. / 16384.)).a, 1., smoothstep(4., 22., own.y));
    float glass = smoothstep(0., .06, c.b - c.r);
    c = light(c, normalize(n), v, mix(.85, .16, glass), 0., mix(.45, 1., smoothstep(0., 12., own.y)), s * ship_shadow(at));
    // Three patterns of lit windows: each house mixes two neighbours of them in its own way.
    vec3 which = max(vec3(0.), 1. - abs(fract(tint.a + vec3(0., .333, .667)) * 3. - 1.)) * (.6 + .9 * fract(tint.a * 7.3));
    pixel = finish(c + vec3(3.4, 1.9, .75) * (dot(texture(glow, uv).rgb, which) * burn.x), p);
}
