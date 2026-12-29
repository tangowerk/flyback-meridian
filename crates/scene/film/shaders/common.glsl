#version 310 es
precision highp float;
precision highp sampler2D;
precision highp samplerCube;
precision mediump sampler2DShadow;
uniform mat4 view;     // world to clip; z is the near plane, so depth is near / distance: 1 near by, 0 far away
uniform mat4 near_map; // world to the maps of shadows: the ship's, and that of all that stands still
uniform mat4 far_map;
uniform vec4 eye;      // w: seconds
uniform vec4 to_sun;   // w: height of the picture by its width as the eye sees them, times 1 / tangent of half its opening
uniform vec4 size;     // one pixel, and 1 / tangent
uniform vec4 sun;      // its light; w: 1 at night
uniform vec4 sky;      // light from above; w: how much of the air's own light there is
uniform vec4 turned;   // y: -1 draws the world upside down
const float PI = 3.14159;

float bend(float mu, float g) {
    float d = 1. + g * g - 2. * g * mu;
    return .0796 * (1. - g * g) / (d * sqrt(d));
}
