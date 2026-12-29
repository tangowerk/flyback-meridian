layout(location = 0) in vec3 place;
uniform mat4 put, onto;
void main() { gl_Position = onto * (put * vec4(place, 1.)); }
