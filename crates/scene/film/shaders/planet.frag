in vec3 ray;
layout(location = 0) out vec4 pixel;
uniform sampler2D noise;
uniform vec4 planet; // middle and radius
uniform vec4 zenith;
// The world from outside: seas, land, clouds and the lights of its night, and the air that shows as a thin bright line at its edge.
float hills(vec2 p) { return texture(noise, p).r * .6 + texture(noise, p * 3.7 + .31).r * .28 + texture(noise, p * 13.3 + .73).r * .12; }
void main() {
    vec3 v = normalize(ray), o = eye.xyz - planet.xyz;
    float high = length(o), b = dot(o, v), away = (high - planet.w) * (high + planet.w), root = b * b - away, thin = planet.w * .011;
    vec3 near = b < 0. ? o - v * b : o, c = vec3(0.);
    float h = length(near) - planet.w, mu = dot(v, to_sun.xyz), far = 60000.;
    if (root > 0. && b < 0.) {
        far = -b - sqrt(root);
        vec3 n = normalize(o + v * far);
        vec2 p = n.xz / (1. + abs(n.y));
        float day = dot(n, to_sun.xyz), up = max(-dot(n, v), 0.), lit = smoothstep(-.06, .22, day), land = smoothstep(.50, .54, hills(p * 1.3 + .17));
        float cloud = smoothstep(.47, .72, hills(p * 2.3 + vec2(eye.w * .00025, 0.) + texture(noise, p * 1.1).r * .22));
        vec3 light = sun.rgb * lit * mix(vec3(1., .42, .16), vec3(1.), smoothstep(0., .4, day));
        vec3 ground = mix(vec3(.006, .022, .05), mix(vec3(.035, .06, .022), vec3(.16, .115, .07), hills(p * 5.1)), land);
        float shine = pow(max(dot(n, normalize(to_sun.xyz - v)), 0.), 90.) * (1. - land) * 1.6;
        c = (ground + shine) * light * (1. - cloud) + vec3(.62) * light * cloud;
        // Towns where there is land, as lines and points.
        float town = smoothstep(.58, .74, texture(noise, p * 190.).r) * smoothstep(.50, .66, texture(noise, p * 23.).r) * smoothstep(.42, .6, texture(noise, p * 5.).r) * land;
        c += vec3(1., .60, .26) * (town * 1.1 * (1. - lit) * (1. - cloud * .8));
        float air = 1. - exp(-.16 / max(up, .05));
        c = c * (1. - air * .75) + vec3(.10, .24, .62) * sun.rgb * (.11 * air * smoothstep(-.12, .3, day));
        h = 0.;
    } else {
        c = sun.rgb * (smoothstep(.99982, .99992, mu) * 40.);
    }
    // At the edge: red light gets through where the air is thickest, blue is scattered high up.
    float at_edge = dot(normalize(near), to_sun.xyz), edge = root > 0. && b < 0. ? exp(-max(planet.w * .02, sqrt(max(root, 0.))) / (planet.w * .10)) : 1.;
    vec3 layers = exp(-max(h, 0.) / (thin * vec3(.42, .72, 1.25)));
    float forward = .35 + 4. * bend(mu, .55) + 5. * bend(mu, .86);
    c += layers * vec3(.62, .62, 1.) * sun.rgb * (edge * .10 * forward * smoothstep(-.30, .08, at_edge));
    pixel = vec4(squeeze(c + zenith.rgb * .002), min(far, 60000.));
}
