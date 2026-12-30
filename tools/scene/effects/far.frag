in vec3 at;
uniform sampler2D baked, grass;
// Land that isn't near: colour and light were calculated before, as the sun hardly moves; a little of the ground's grain on top.
void main() {
    vec3 c = texture(baked, at.xz / 16384. + .5).rgb * 4.;
    c *= .55 + 2.2 * texture(grass, at.xz / 190.).g;
#ifdef NIGHT
    c *= vec3(.012, .016, .026);
#endif
#ifdef SHADOW
    // The ship's shadow only: that of the land is in the texture.
    vec3 s = (shade[0] * vec4(at, 1.)).xyz;
    if (all(lessThan(abs(s - .5), vec3(.49)))) c *= .35 + .65 * textureLod(near_shadow, s, 0.);
#endif
    pixel = finish(c, at * vec3(1., mirror.y, 1.));
}
