// Sharp pixels with dark gaps between the lines.
void main() {
    vec2 q = place(), p = pixel(q), c = floor(p) + .5, f = p - c;
    vec3 light = at(vec2(sharp(c.x, f.x, more.y), c.y));
    light *= mix(1., exp(-8. * f.y * f.y), amount.y);
    colour = vec4(sqrt(light * more.x) * inside(q), 1.);
}
