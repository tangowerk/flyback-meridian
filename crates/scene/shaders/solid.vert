#version 310 es
// Facets: colour and direction of a triangle come from its last corner (src/mesh.rs), so that corners can be shared.
layout(location = 0) in vec3 place;
layout(location = 1) in vec4 facing; // and how much it shines by itself
layout(location = 2) in vec4 paint;
// Rows that make clip x, clip y and the distance along the view.
uniform vec4 to_x, to_y, to_w;
// Row that makes the height above the ground, in the mesh's own directions; the camera; the direction to the sun.
uniform vec4 up;
uniform vec4 eye; // w: how much haze thins out with the height
uniform vec4 sun; // w: how thick the haze is
uniform vec3 sunlight, skylight;
uniform float near;
flat out vec3 colour;
out vec2 haze; // how much, and how far towards the sun
void main() {
    vec4 p = vec4(place, 1.);
    float w = dot(to_w, p);
    // Depth is near / distance: 1 at the near plane, 0 far away, exact enough everywhere as a float.
    gl_Position = vec4(dot(to_x, p), dot(to_y, p), near, w);
    float side = dot(facing.xyz, up.xyz) * .5 + .5;
    vec3 light = sunlight * max(dot(facing.xyz, sun.xyz), 0.) + skylight * side;
    colour = paint.rgb * mix(light, vec3(1.5), facing.w);
    vec3 view = place - eye.xyz;
    float far = inversesqrt(dot(view, view));
    float towards = max(dot(view, sun.xyz) * far, 0.);
    towards *= towards;
    haze = vec2(1. - exp2(-sun.w / far * exp2(-eye.w * max(dot(up, p), 0.))), towards * towards);
}
