layout(location = 0) in vec2 place;
layout(location = 1) in vec4 spot;  // direction; w: 1 / 32767 of the brightest
layout(location = 2) in vec4 paint;
uniform vec4 lamps; // y: brightness of the stars
out vec2 at;
flat out vec3 colour;
void main() {
    vec3 d = normalize(spot.xyz);
    vec4 p = view * vec4(eye.xyz + d * 1000., 1.);
    // Most are small and faint, few are large; they twinkle, more near the horizon.
    float bright = spot.w * (1. / 32767.), r = 1.1 + 2.6 * bright;
    float blink = 1. + (.12 + .4 * exp(-d.y * 6.)) * sin(eye.w * (5. + 6. * paint.a) + paint.a * 60.);
    colour = paint.rgb * (bright * bright * blink * lamps.y * smoothstep(0., .12, d.y));
    gl_Position = vec4(p.xy + place * r * 2. * size.xy * p.w, 0., p.w);
    at = place;
}
