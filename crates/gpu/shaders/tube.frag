// A TV set: bent glass, glow, stripes of phosphor.
void main() {
    vec2 q = bent(place()), p = pixel(q), c = floor(p) + .5, f = p - c;
    float x = sharp(c.x, f.x, more.y);
    vec3 light = beam(at(vec2(x, c.y)), at(vec2(x, c.y + (f.y < 0. ? -1. : 1.))), f.y);
    light += amount.z * (at(p + vec2(-1.5, -1.5)) + at(p + vec2(1.5, -1.5)) + at(p + vec2(-1.5, 1.5)) + at(p + vec2(1.5, 1.5)));
    float m = mod(gl_FragCoord.x, 3.);
    light *= 1. + amount.w * vec3(m < 1. ? 1. : -.5, m >= 1. && m < 2. ? 1. : -.5, m >= 2. ? 1. : -.5);
    colour = vec4(sqrt(light * more.x) * inside(q), 1.);
}
