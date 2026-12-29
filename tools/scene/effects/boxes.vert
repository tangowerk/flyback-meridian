layout(location = 0) in vec3 place;
layout(location = 1) in vec4 where;
uniform mat4 onto;
void main() { gl_Position = onto * vec4(vec3(where.x, 20., where.y) + place * vec3(where.z, where.w, where.z), 1.); }
