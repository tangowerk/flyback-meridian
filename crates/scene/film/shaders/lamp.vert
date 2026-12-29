layout(location = 0) in vec2 place;
layout(location = 1) in vec4 spot;  // x, y, z in 1/4, 1/8, 1/4 m, radius in cm
layout(location = 2) in vec4 paint; // a: brightness
uniform vec4 lamps; // brightness of all
out vec2 at;
flat out vec3 colour;
void main() {
    vec4 p = view * vec4(spot.xyz * vec3(.25, .125, .25) * vec3(1., turned.y, 1.), 1.);
    // Never smaller than about two pixels: then it gets dimmer instead.
    float own = spot.w * .01, r = max(own, p.w * 1.3 * size.y);
    colour = paint.rgb * paint.rgb * (paint.a * 2. * lamps.x * (own * own) / (r * r));
    gl_Position = p + vec4(place * r * vec2(to_sun.w, size.z), 0., 0.);
    at = place;
}
