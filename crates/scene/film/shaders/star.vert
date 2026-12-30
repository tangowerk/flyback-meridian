layout(location = 0) in vec2 place;
layout(location = 1) in vec4 spot;  // direction; w: how bright, from 0 to 1
layout(location = 2) in vec4 paint;
uniform vec4 planet; // in space: its middle and radius
uniform vec4 lamps; // y: brightness of the stars
out vec2 at;
flat out vec3 colour;
void main() {
    vec3 d = normalize(spot.xyz), o = eye.xyz - planet.xyz;
    float seen = smoothstep(0., .12, d.y), high = length(o);
    if (planet.w > 0.) {
        // Below there are some, too, where the world doesn't hide them.
        d.y *= paint.a < .5 ? -1. : 1.;
        float b = dot(o, d);
        seen = b < 0. && b * b > (high - planet.w * 1.01) * (high + planet.w * 1.01) ? 0. : 1.;
    }
    vec4 p = view * vec4(eye.xyz + d * 1000., 1.);
    // Of a field's lines there are half as many as there are pixels beside each other: round is what the eye sees, but never less than most of a line.
    float tall = size.x / size.y * size.z / to_sun.w;
    // Most are small and faint, few are large; they twinkle, more near the horizon.
    float bright = spot.w, r = .9 + 1.3 * bright * bright;
    float blink = 1. + (.12 + .4 * exp(-abs(d.y) * 6.) * step(planet.w, 0.)) * sin(eye.w * (5. + 6. * paint.a) + paint.a * 60.);
    colour = paint.rgb * (bright * bright * blink * lamps.y * seen);
    gl_Position = vec4(p.xy + place * vec2(r, max(r * tall, .75)) * 2. * size.xy * p.w, 0., p.w);
    at = place;
}
