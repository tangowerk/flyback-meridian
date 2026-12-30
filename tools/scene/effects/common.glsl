#version 310 es
precision highp float;
precision highp sampler2D;
precision highp samplerCube;
precision highp sampler2DShadow;
layout(std140) uniform World {
    mat4 view;     // world to clip
    mat4 shade[2]; // world to shadow map, near and far
    mat4 before;   // `view` of the picture before
    vec4 eye;      // w: time
    vec4 sun;      // w: height of the picture by its width, as the eye sees them
    vec4 size;     // of the picture, and one by it
};
// Light of the evening sun, and what the air scatters for each metre.
// At night it is the moon, and the sky has as much less of everything.
#ifdef NIGHT
const vec3 SUN = vec3(.10, .13, .20);
const float SKY = .014;
#else
const vec3 SUN = vec3(8.5, 5.4, 2.9);
const float SKY = 1.;
#endif
const vec3 RAY = vec3(.9e-5, 2.0e-5, 4.6e-5), MIE = vec3(1.0e-5);
const float THIN = 1. / 1400.;

float bend(float mu, float g) {
    float d = 1. + g * g - 2. * g * mu;
    return .0796 * (1. - g * g) / (d * sqrt(d));
}

// What comes in along a ray through air that gets thinner with the height, and in alpha what is left of the light behind it.
vec4 air(vec3 v, float far) {
    float k = v.y * THIN, way = abs(k * far) < .001 ? far : (1. - exp(-k * far)) / k;
    float much = exp(-max(eye.y, 0.) * THIN) * way, mu = dot(v, sun.xyz);
    vec3 left = exp(-(RAY + MIE) * much);
    vec3 in_ = (RAY * (.0597 * (1. + mu * mu)) + MIE * bend(mu, .74)) / (RAY + MIE) * 5.;
    return vec4(SUN * in_ * (1. - left), dot(left, vec3(.3333)));
}

vec3 sky(vec3 v) {
    return air(v, min(60000., 9000. / max(v.y, .02))).rgb + vec3(.03, .07, .17) * (.3 + max(v.y, 0.));
}
