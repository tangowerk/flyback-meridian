layout(location = 0) in vec4 place;
uniform mat4 put, onto;
uniform vec4 mirror; // the units of the mesh
void main() { gl_Position = onto * (put * vec4(place.xyz * mirror.xyz, 1.)); }
