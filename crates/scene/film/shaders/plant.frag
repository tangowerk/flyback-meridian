in vec3 at, own, n;
in vec2 uv;
flat in vec4 tint;
flat in vec3 side;
uniform sampler2D atlas;
void main() {
    vec4 t = texture(atlas, uv);
#ifdef LEAVES
    // So many of the pixel's samples as the leaves cover of it: the chip makes that from the alpha that is written.
    float much = clamp((t.a - .5) / max(fwidth(t.a), .02) + .5, 0., 1.);
    if (much == 0.) discard;
#endif
    vec3 p = at * vec3(1., turned.y, 1.), m = normalize(n);
    float nl = max(dot(m, to_sun.xyz), 0.) * .8 + .2 * max(dot(m, -to_sun.xyz), 0.);
    vec3 c = t.rgb * tint.rgb * 2. * (sun.rgb * (nl * ship_shadow(at) / PI) + sky.rgb * (.55 + .45 * m.y));
    pixel = finish(c, p);
#ifdef LEAVES
    pixel.a = much;
#endif
}
