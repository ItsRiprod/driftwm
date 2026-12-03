precision highp float;
varying vec2 v_coords;
uniform float alpha;
uniform vec2 size;
uniform vec4 u_ab;
uniform vec2 u_c;
uniform float u_aa_scale;
uniform vec4 u_color;

float cross2(vec2 a, vec2 b) {
    return a.x * b.y - a.y * b.x;
}

float sd_triangle(vec2 p, vec2 p0, vec2 p1, vec2 p2) {
    vec2 e0 = p1 - p0;
    vec2 e1 = p2 - p1;
    vec2 e2 = p0 - p2;
    vec2 v0 = p - p0;
    vec2 v1 = p - p1;
    vec2 v2 = p - p2;
    vec2 q0 = v0 - e0 * clamp(dot(v0, e0) / dot(e0, e0), 0.0, 1.0);
    vec2 q1 = v1 - e1 * clamp(dot(v1, e1) / dot(e1, e1), 0.0, 1.0);
    vec2 q2 = v2 - e2 * clamp(dot(v2, e2) / dot(e2, e2), 0.0, 1.0);
    float s = sign(cross2(e0, e2));
    vec2 d = min(min(vec2(dot(q0, q0), s * cross2(v0, e0)),
                     vec2(dot(q1, q1), s * cross2(v1, e1))),
                 vec2(dot(q2, q2), s * cross2(v2, e2)));
    return -sqrt(d.x) * sign(d.y);
}

void main() {
    vec2 p = v_coords * size;
    float d = sd_triangle(p, u_ab.xy, u_ab.zw, u_c);
    gl_FragColor = u_color * clamp(0.5 - d * u_aa_scale, 0.0, 1.0) * alpha;
}
