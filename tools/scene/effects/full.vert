out vec2 uv;
out vec3 ray;
uniform mat4 rays;
void main() {
    vec2 p = vec2(gl_VertexID == 1 ? 3. : -1., gl_VertexID == 2 ? 3. : -1.);
    uv = p * .5 + .5;
    ray = (rays * vec4(p, 1., 1.)).xyz;
    gl_Position = vec4(p, FAR, 1.);
}
