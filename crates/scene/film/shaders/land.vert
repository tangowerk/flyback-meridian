layout(location = 0) in vec4 place; // y in 1/8 m
out vec3 at;
void main() {
    at = place.xyz * vec3(1., .125, 1.);
    if (turned.y < 0.) at.y = max(at.y, 0.); // what is under water has no mirror image
    gl_Position = view * vec4(at * vec3(1., turned.y, 1.), 1.);
}
