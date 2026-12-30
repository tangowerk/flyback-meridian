layout(location = 0) in vec2 place;
layout(location = 1) in vec4 where; // of the picture: left, upper edge, width, height
layout(location = 2) in vec4 piece; // of the texture: the same
layout(location = 3) in vec4 more;  // how much of it is there, how much it shines, 1: only a shade
out vec2 uv;
flat out vec3 shown;
void main() {
    vec2 p = place * .5 + .5;
    uv = piece.xy + p * piece.zw;
    shown = more.xyz;
    gl_Position = vec4((where.xy + p * where.zw) * 2. - 1., 0., 1.);
}
