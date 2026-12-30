layout(location = 0) in vec3 place;
layout(location = 1) in vec4 facing;
layout(location = 2) in vec2 where;
layout(location = 3) in vec4 spot;  // x, y, z in 1/4, 1/8, 1/4 m, and the turn
layout(location = 4) in vec4 large; // width, height, depth, kind
layout(location = 5) in vec4 paint;
uniform vec4 unit; // of the size; w: metres where things end

vec3 turn(vec3 p) {
    float a = spot.w * (PI / 32768.), s = sin(a), c = cos(a);
    return vec3(p.x * c + p.z * s, p.y, p.z * c - p.x * s);
}
vec3 stand(float much) { return spot.xyz * vec3(.25, .125, .25) + turn(place * large.xyz * unit.xyz * much); }
