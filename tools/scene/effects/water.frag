in vec3 at;
in vec4 clip;
uniform sampler2D waves, mirrored;
void main() {
    vec3 v = at - eye.xyz;
    float far = length(v), t = eye.w;
    v /= far;
    vec2 d = texture(waves, at.xz / 41. + t * vec2(.03, .021)).xy + texture(waves, at.xz / 157. - t * vec2(.013, .02)).xy + texture(waves, at.xz / 1100. + t * .003).xy - 1.5;
    vec3 n = normalize(vec3(d.x, 3.2, d.y));
    float f = .02 + .98 * pow(1. - max(-dot(v, n), 0.), 5.);
    vec2 s = clip.xy / clip.w * .5 + .5;
    vec3 c = texture(mirrored, s + d * vec2(.04, .09) / (1. + far * .002)).rgb;
    vec3 h = normalize(sun.xyz - v);
    pixel = finish(mix(vec3(.010, .045, .06), c, f) + SUN * pow(max(dot(n, h), 0.), 500.) * 6. * shadow(at), at);
}
