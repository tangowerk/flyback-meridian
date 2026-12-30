in vec3 at;
in vec4 clip;
flat in vec4 colour;
flat in vec3 piece;
layout(location = 0) out vec4 pixel;
uniform sampler2D scene, noise;
void main() {
    float a = max(1. - dot(at.xy, at.xy), 0.) * texture(noise, at.xy * .13 + piece.yz * 7.).r * 1.7;
    // Soft where it meets something: the scene has its distance in alpha.
    a *= clamp((texture(scene, clip.xy / clip.w * .5 + .5).a - clip.w) / at.z, 0., 1.) * colour.a;
    // Lit by the sun and the sky, or glowing by itself.
    // Its upper side has the sun, the lower one only the blue of the sky.
    float side = smoothstep(-.7, .6, at.y);
    vec3 c = colour.rgb * mix(sun.rgb * mix(.05, .24, side) + sky.rgb * mix(vec3(.55, .62, .80), vec3(.8), side), vec3(9.), piece.x);
    pixel = vec4(c * a, a * (1. - piece.x));
}
