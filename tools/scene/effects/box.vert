layout(location = 0) in vec3 place;
layout(location = 1) in vec4 where; // a building: x, z, width, height
uniform vec4 mirror;
out vec3 at;
out vec2 wall;
flat out vec3 n;
flat out float seed;
void main() {
    at = vec3(where.x, 20., where.y) + place * vec3(where.z, where.w, where.z);
    int side = gl_VertexID / 6;
    n = side == 0 ? vec3(0., 0., 1.) : side == 1 ? vec3(1., 0., 0.) : side == 2 ? vec3(0., 0., -1.) : side == 3 ? vec3(-1., 0., 0.) : vec3(0., 1., 0.);
    wall = vec2((side & 1) == 0 ? place.x : place.z, place.y) * where.zw;
    seed = where.x * .37 + where.y * .11 + float(side);
    gl_Position = view * vec4(at * vec3(1., mirror.y, 1.), 1.);
}
