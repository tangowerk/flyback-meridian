// No tube, only pixels without hard steps.
void main() {
    vec2 q = place(), p = pixel(q), c = floor(p) + .5, f = p - c;
    vec3 light = at(vec2(sharp(c.x, f.x, more.y), sharp(c.y, f.y, more.y)));
    colour = vec4(sqrt(light * more.x) * inside(q), 1.);
}
