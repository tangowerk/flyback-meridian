in vec3 at, own, n;
flat in vec4 tint;
flat in vec3 side;
uniform vec4 glow; // z: share of the windows with light, w: how bright
void main() {
    vec3 p = at * vec3(1., turned.y, 1.), v = p - eye.xyz;
    float far = length(v), roof = step(.6, side.y);
    vec2 w = vec2(abs(side.x) > abs(side.z) ? own.z : own.x, own.y) / vec2(2.8, 3.4), cell = floor(w), f = fract(w), wide = fwidth(w);
    // Far away the windows are one glow.
    float fine = clamp(1.7 - max(wide.x, wide.y) * 2.2, 0., 1.), on = fract(sin(dot(cell, vec2(12.99, 78.23)) + tint.a * 91.7) * 43758.5);
    float pane = mix(.36, step(.18, f.x) * step(f.x, .86) * step(.28, f.y) * step(f.y, .88), fine) * (1. - roof);
    vec3 base = tint.rgb * tint.rgb * mix(.95, .75, roof);
    vec3 c = light(mix(base, vec3(.03, .045, .06), pane), normalize(n), v / far, mix(.8, .14, pane), 0., .55 + .45 * clamp(own.y * .06, 0., 1.), still_shadow(at + n * .7) * ship_shadow(at));
    vec3 lamp = mix(vec3(3.2, 1.75, .62), vec3(2.2, 2.3, 2.5), step(.82, fract(on * 7.)));
    float lit = mix(glow.z, step(1. - glow.z, on) * (.5 + fract(on * 13.)), fine);
    pixel = finish(c + lamp * (pane * lit * glow.w), p);
}
