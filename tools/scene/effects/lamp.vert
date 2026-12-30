layout(location = 0) in vec2 place;
layout(location = 1) in vec4 where; // xyz, size
layout(location = 2) in vec4 paint;
out vec2 at;
flat out vec3 colour;
void main() {
    vec4 p = view * vec4(where.xyz, 1.);
    // Never smaller than about two pixels: then it gets dimmer instead.
    float r = max(where.w, p.w * 2. * size.w);
    colour = paint.rgb * 14. * (where.w * where.w) / (r * r);
    gl_Position = p + vec4(place * r * 2. * vec2(sun.w, 1.), 0., 0.);
    at = place;
}
