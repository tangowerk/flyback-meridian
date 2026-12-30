in vec3 at, n;
in vec4 t;
in vec2 uv;
in float along_it;
uniform sampler2D ship_colour, ship_bump, ship_stuff, ship_glow;
uniform vec4 glow; // how bright: windows, engines; z: up to where along the ship the sun shines; w: light from the ground below
void main() {
    vec3 v = normalize(at * vec3(1., turned.y, 1.) - eye.xyz), m = normalize(n);
    vec2 d = texture(ship_bump, uv).xy * 2. - 1.;
    vec3 s = normalize(t.xyz - m * dot(t.xyz, m)), b = cross(m, s) * t.w, k = texture(ship_stuff, uv).rgb, own = texture(ship_glow, uv).rgb;
    m = normalize(m * sqrt(max(1. - dot(d, d), 0.)) + s * d.x + b * d.y);
    vec3 c = light(texture(ship_colour, uv).rgb, m, v, k.g, k.b, k.r, ship_shadow(at + normalize(n) * .15) * smoothstep(3., -3., along_it - glow.z));
    c += texture(ship_colour, uv).rgb * vec3(1., .66, .40) * (glow.w * (.55 - .45 * m.y) * (1. - k.b * .6));
    // In space: the bright air at the edge of the world shows its outline before the sun comes.
    if (glow.z < 900.) c += vec3(.16, .36, .85) * (pow(1. - max(dot(m, -v), 0.), 2.5) * max(.45 + .55 * dot(m, to_sun.xyz), 0.) * .9);
    // Blue is the engines, the rest windows and lamps.
    pixel = finish(c + own * (own.b > own.r ? glow.y : glow.x), at * vec3(1., turned.y, 1.));
}
