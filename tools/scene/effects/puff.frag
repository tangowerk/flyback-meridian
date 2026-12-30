in vec3 at;
in vec4 clip;
flat in vec4 colour;
layout(location = 0) out vec4 pixel;
uniform sampler2D scene, noise;
void main() {
    float a = max(1. - dot(at.xy, at.xy), 0.) * texture(noise, at.xy * .13 + colour.xy * 7.).r * 1.7;
    // Soft where it meets something: the scene has its distance in alpha.
    a *= clamp((texture(scene, clip.xy / clip.w * .5 + .5).a - clip.w) / at.z, 0., 1.) * colour.a;
    pixel = vec4(colour.rgb * 3. * a, a);
}
