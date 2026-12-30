out vec3 at, own, n;
out vec2 uv;
flat out vec4 tint;
flat out vec3 side;
void main() {
    // They shrink into the ground over the last part of the way, so that nothing pops: behind that the painted ground shows them.
    float much = clamp((unit.w - distance(spot.xyz * vec3(.25, .125, .25), eye.xyz)) / (unit.w * .15), 0., 1.);
    at = stand(much);
    n = turn(facing.xyz);
    side = facing.xyz;
    own = (place + vec3(.5, 0., .5)) * large.xyz * unit.xyz;
    uv = where;
    tint = paint;
    gl_Position = view * vec4(at * vec3(1., turned.y, 1.), 1.);
}
