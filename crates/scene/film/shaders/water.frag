in vec3 at;
in vec4 clip;
uniform sampler2D waves, mirrored;
uniform vec4 deep; // colour of the sea; w: how rough
void main() {
    vec3 v = at - eye.xyz;
    float far = length(v), t = eye.w;
    v /= far;
    vec2 d = texture(waves, at.xz / 41. + t * vec2(.03, .021)).xy + texture(waves, at.xz / 157. - t * vec2(.013, .02)).xy + texture(waves, at.xz / 1100. + t * .003).xy - 1.5;
    vec3 n = normalize(vec3(d.x, deep.w, d.y));
    float f = .02 + .98 * pow(1. - max(-dot(v, n), 0.), 5.);
    vec2 s = clip.xy / clip.w * .5 + .5;
    vec3 c = open_(texture(mirrored, s + d * vec2(.04, .09) / (1. + far * .002)).rgb);
    float shine = pow(max(dot(n, normalize(to_sun.xyz - v)), 0.), 420.);
    pixel = finish(mix(deep.rgb, c, f) + sun.rgb * (shine * 6. * ship_shadow(at)), at);
}
