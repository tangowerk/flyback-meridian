layout(location = 0) in vec2 place;
layout(location = 1) in vec4 where;
layout(location = 2) in vec4 paint;
out vec3 at;
out vec4 clip;
flat out vec4 colour;
void main() {
    vec4 p = view * vec4(where.xyz, 1.);
    at = vec3(place, where.w);
    colour = paint;
    clip = gl_Position = p + vec4(place * where.w * 2. * vec2(sun.w, 1.), 0., 0.);
}
