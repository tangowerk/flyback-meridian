layout(location = 0) in vec2 place;
out vec3 at;
out vec4 clip;
void main() {
    at = vec3(eye.x + place.x * 30000., 0., eye.z + place.y * 30000.);
    clip = gl_Position = view * vec4(at, 1.);
}
