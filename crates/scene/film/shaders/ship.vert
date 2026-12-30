layout(location = 0) in vec3 place;
layout(location = 1) in vec4 facing;
layout(location = 2) in vec4 along;
layout(location = 3) in vec2 where;
uniform mat4 put;
out vec3 at, n;
out vec4 t;
out vec2 uv;
out float along_it;
void main() {
    at = (put * vec4(place, 1.)).xyz;
    n = mat3(put) * facing.xyz;
    t = vec4(mat3(put) * along.xyz, along.w);
    uv = where;
    along_it = place.z;
    gl_Position = view * vec4(at * vec3(1., turned.y, 1.), 1.);
}
