out vec3 at, own, n;
out vec2 uv;
flat out vec4 tint;
flat out vec3 side;
void main() {
    at = stand();
    n = turn(facing.xyz);
    side = facing.xyz;
    own = (place + vec3(.5, 0., .5)) * large.xyz * unit.xyz;
    uv = where;
    tint = paint;
    gl_Position = view * vec4(at * vec3(1., turned.y, 1.), 1.);
}
