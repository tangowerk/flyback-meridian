in vec2 uv;
layout(location = 0) out vec4 pixel;
uniform sampler2D scene, soft, bloom, streaks;
uniform vec4 grade; // exposure, contrast, saturation, bloom
uniform vec4 tint;  // colour of the light; w: streaks
uniform vec4 shadows; // colour added where it is dark; w: 0 is black
uniform vec4 grain;   // brightest value, one step of the screen, and where the noise begins
#ifdef VEILED
uniform sampler2D noise;
uniform vec4 veil;    // cloud before the eye: how much, how bright, how much of the evening is in it
#endif
void main() {
    vec3 c = open_(texture(scene, uv).rgb);
    vec4 s = texture(soft, uv);
    c = c * (1. - s.a) + s.rgb + texture(bloom, uv).rgb * grade.w + texture(streaks, uv).rgb * tint.rgb * tint.w;
    c *= tint.rgb * grade.x;
    // More colour before the curve, which takes some from what is bright; and darker to the edges.
    float y = dot(c, vec3(.2126, .7152, .0722));
    // Not where it is very bright, or the glow of the sun turns to pure yellow.
    c = max(mix(vec3(y), c, mix(grade.z, 1., smoothstep(.8, 5., y))), 0.);
    vec2 e = uv - .5;
    c *= 1. - dot(e, e) * .7;
    // Curve of film: Narkowicz' fit of ACES.
    c = clamp(c * (2.51 * c + .03) / (c * (2.43 * c + .59) + .14), 0., 1.);
    c = sqrt(c);
    c = mix(c, c * c * (3. - 2. * c), grade.y);
    c = (c + shadows.rgb * (1. - c) * (1. - c)) * shadows.w;
#ifdef VEILED
    // Flying through it: two pictures of the cloud in turns, each growing out of the middle while it comes and goes.
    vec2 f = fract(eye.w * 1.25 + vec2(0., .5)), share = 1. - abs(f * 2. - 1.), turn = floor(eye.w * 1.25 + vec2(0., .5)) * .37;
    vec2 p = e * vec2(1.33, 1.) * (1.15 - .75 * f.x) + turn.x, q = e * vec2(1.33, 1.) * (1.15 - .75 * f.y) + turn.y + .53;
    float n = (texture(noise, p * .8).r * .6 + texture(noise, p * 2.9).r * .4) * share.x + (texture(noise, q * .8).r * .6 + texture(noise, q * 2.9).r * .4) * share.y;
    vec3 white = mix(vec3(.86, .93, 1.), vec3(1., .86, .74), veil.z) * veil.y * (.72 + .56 * n);
    c = mix(c, white * (1. - dot(e, e) * .35), smoothstep(1. - veil.x * 1.25, 1.35 - veil.x * 1.25, n));
#endif
    // Noise of one step against bands.
    c = c * grain.x + fract(52.9829 * fract(dot(gl_FragCoord.xy, vec2(.06711056, .00583715)) + eye.w * 7.13)) * grain.y + grain.z;
    pixel = vec4(c, 1.);
}
