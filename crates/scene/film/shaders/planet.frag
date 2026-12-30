in vec3 ray;
layout(location = 0) out vec4 pixel;
uniform sampler2D noise;
uniform vec4 planet; // middle and radius
uniform vec4 zenith;
// The world from outside: seas, land, clouds and the lights of its night, and the air that shows as a thin bright line at its edge.
float hills(vec2 p) { return texture(noise, p).r * .6 + texture(noise, p * 3.7 + .31).r * .28 + texture(noise, p * 13.3 + .73).r * .12; }
// A layer of clouds, `up` over the ground: its colour in the light, and how much it covers. It can be seen from above and from below.
vec4 layer(vec3 o, vec3 v, float high, float b, float up, float k, float soft, vec3 light, vec3 haze) {
    float r = planet.w + up, root = b * b - (high - r) * (high + r);
    if (root < 0.) return vec4(0.);
    float t = high > r ? -b - sqrt(root) : -b + sqrt(root);
    if (t < 0.) return vec4(0.);
    vec2 p = (o + v * t).xz * k, s = to_sun.xz * .035;
    float d = texture(noise, p).r * .62 + texture(noise, p * 3.1 + .37).r * .27 + texture(noise, p * 9.7 + .11).r * .11;
    // Thinner towards the sun: it is lit; thicker: another part of it stands before the sun.
    float n = texture(noise, p + s).r * .62 + texture(noise, (p + s) * 3.1 + .37).r * .27 + .055, lit = clamp(.45 + (d - n) * 9., 0., 1.) * (high > r ? 1. : .45);
    float much = smoothstep(.55 - soft, .57 + soft, d) * smoothstep(.015, .08, sqrt(root) / r), far = 1. - exp(-t / (18. * up + 500.));
    vec3 c = mix(vec3(.07, .12, .23), vec3(.70, .68, .65), lit) * light * mix(1., .72, much * much);
    return vec4(mix(c, haze, far), much);
}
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
        // Two grids that never fit each other: no pattern that repeats.
        float region = smoothstep(.46, .70, texture(noise, p * 19.).r * .6 + texture(noise, mat2(.8, .6, -.6, .8) * p * 47.).r * .4) * land;
        float town = region * (.05 + smoothstep(.30, .52, texture(noise, p * 830.).r * texture(noise, mat2(.6, .8, -.8, .6) * p * 1370.).r));
        c += vec3(1., .60, .26) * (town * 1.1 * (1. - lit) * (1. - cloud * .8));
        float air = 1. - exp(-.16 / max(up, .05));
        c = c * (1. - air * .75) + vec3(.10, .24, .62) * sun.rgb * (.11 * air * smoothstep(-.12, .3, day));
        h = 0.;
    } else {
        c = sun.rgb * (smoothstep(.99982, .99992, mu) * 40.);
    }
    // Near it the clouds have height: three layers, the lowest first.
    float over = high - planet.w, close = smoothstep(430., 330., over);
    if (close > 0.) {
        vec3 light = sun.rgb * .36, haze = vec3(.20, .33, .56) * light;
        vec4 one = layer(o, v, high, b, 3., .0048, .17, light, haze), two = layer(o, v, high, b, 34., .0013, .11, light, haze), three = layer(o, v, high, b, 95., .0006, .10, light, haze);
        c = mix(c, haze, close * (root > 0. && b < 0. ? mix(.97, .75, smoothstep(60., 330., over)) : 0.));
        c = mix(c, one.rgb, one.a * close * step(3., over));
        c = mix(c, two.rgb, two.a * close * .92);
        c = mix(c, three.rgb, three.a * close * .8);
    }
    // At the edge: red light gets through where the air is thickest, blue is scattered high up.
    float at_edge = dot(normalize(near), to_sun.xyz), edge = root > 0. && b < 0. ? exp(-max(planet.w * .02, sqrt(max(root, 0.))) / (planet.w * .10)) : 1.;
    vec3 layers = exp(-max(h, 0.) / (thin * vec3(.42, .72, 1.25)));
    float forward = .35 + 4. * bend(mu, .55) + 5. * bend(mu, .86);
    c += layers * vec3(.62, .62, 1.) * sun.rgb * (edge * .10 * forward * smoothstep(-.30, .08, at_edge));
    pixel = vec4(squeeze(c + zenith.rgb * .002), min(far, 60000.));
}
