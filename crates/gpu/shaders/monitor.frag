// A monitor of its time: sharper, nearly flat, with a fine mask.
void main() {
    vec2 q = bent(place()), p = pixel(q), c = floor(p) + .5, f = p - c;
    float x = sharp(c.x, f.x, more.y);
    vec3 light = beam(at(vec2(x, c.y)), at(vec2(x, c.y + (f.y < 0. ? -1. : 1.))), f.y);
    float odd = mod(floor(gl_FragCoord.x) + floor(gl_FragCoord.y), 2.) * 2. - 1.;
    light *= 1. + amount.w * vec3(odd, -odd, odd);
    colour = vec4(sqrt(light * more.x) * inside(q), 1.);
}
