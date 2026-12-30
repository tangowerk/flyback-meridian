in vec3 at;
in vec2 wall;
flat in vec3 n;
flat in float seed;
void main() {
    vec3 p = at * vec3(1., mirror.y, 1.), v = p - eye.xyz;
    float far = length(v), fine = clamp(1.8 - far / 900., 0., 1.);
    vec2 w = wall / vec2(3., 3.6), cell = floor(w), f = fract(w);
    float on = fract(sin(dot(cell, vec2(12.99, 78.23)) + seed) * 43758.5), roof = step(.5, n.y);
    // Far away the windows are one glow.
    float pane = mix(.27, step(.2, f.x) * step(f.x, .84) * step(.3, f.y) * step(f.y, .85), fine) * (1. - roof);
    vec3 c = light(vec3(.20, .20, .22), n, v / far, mix(.7, .12, pane), 0., 1., shadow(at + n));
    pixel = finish(c + vec3(2.6, 1.5, .6) * pane * mix(.35, step(.6, on) * (.4 + on), fine), p);
}
