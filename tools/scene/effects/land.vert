layout(location = 0) in vec4 place; // y in 1/8 m
uniform vec4 mirror; // y: -1 upside down
out vec3 at;
void main() {
    at = place.xyz * vec3(1., .125, 1.);
    if (mirror.y < 0.) at.y = max(at.y, 0.); // what is under water has no mirror image
    gl_Position = view * vec4(at * vec3(1., mirror.y, 1.), 1.);
}
