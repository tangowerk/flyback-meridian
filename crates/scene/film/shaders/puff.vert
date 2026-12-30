layout(location = 0) in vec2 place;
layout(location = 1) in vec4 spot;  // metres, radius
layout(location = 2) in vec4 paint;
layout(location = 3) in vec4 more;  // how it glows, its piece of the noise
out vec3 at;
out vec4 clip;
flat out vec4 colour;
flat out vec3 piece;
void main() {
    vec4 p = view * vec4(spot.xyz, 1.);
    at = vec3(place, spot.w);
    colour = vec4(paint.rgb * paint.rgb, paint.a);
    piece = more.xyz;
    clip = gl_Position = p + vec4(place * spot.w * vec2(to_sun.w, size.z), 0., 0.);
}
