uniform mat4 onto;
void main() { gl_Position = onto * vec4(stand(1.), 1.); }
