#version 310 es
precision highp float;
// Over the mirrored world: how much of it is to be seen depends on the angle, and the sun glitters on the waves.
in vec4 at, colour; // xyz: from the eye to here; the colour of deep water
uniform vec4 sun; // direction, and how much it glitters
uniform vec3 towards;
uniform vec3 move; // where the eye is, time
out vec4 pixel;
void main() {
    float far = length(at.xyz);
    vec3 view = at.xyz / far;
    vec2 p = at.xz + move.xy;
    float t = move.z;
    vec2 slope = vec2(sin(p.x * .11 + p.y * .05 + t * 1.1) + sin(p.x * .23 - p.y * .17 + t * 1.7) * .7,
                      sin(p.y * .13 - p.x * .06 + t * 1.3) + sin(p.y * .31 + p.x * .21 + t * 2.1) * .6);
    // Far away they are smaller than a pixel.
    slope *= .045 / (1. + far * .0012);
    vec3 n = normalize(vec3(slope.x, 1., slope.y));
    float mirror = 1. - max(-dot(view, n), 0.);
    float once = mirror * mirror;
    mirror = .04 + .96 * once * once * mirror;
    float spark = max(dot(reflect(view, n), sun.xyz), 0.);
    spark *= spark;
    spark *= spark;
    spark *= spark;
    spark *= spark;
    spark *= spark;
    spark *= spark;
    pixel = vec4(colour.rgb * (1. - mirror) + towards * (spark * sun.w), 1. - mirror);
}
