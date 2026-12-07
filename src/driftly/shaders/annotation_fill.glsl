precision highp float;
varying vec2 v_coords;
uniform float alpha;
uniform vec2 size;
uniform vec4 u_rect;
uniform float u_ring;
uniform float u_radius;
uniform float u_ellipse;
uniform float u_aa_scale;
uniform vec4 u_color;

void main() {
    vec2 half_size = u_rect.zw * 0.5;
    vec2 p = v_coords * size - (u_rect.xy + half_size);
    float d;
    if (u_ellipse > 0.5) {
        vec2 q = p / max(half_size, vec2(0.0001));
        float k = length(q);
        vec2 gradient = q / (max(half_size, vec2(0.0001)) * max(k, 0.0001));
        d = (k - 1.0) / max(length(gradient), 0.0001);
    } else {
        vec2 q = abs(p) - half_size + vec2(u_radius);
        d = length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - u_radius;
    }
    if (u_ring > 0.0) {
        d = abs(d) - u_ring;
    }
    gl_FragColor = u_color * clamp(0.5 - d * u_aa_scale, 0.0, 1.0) * alpha;
}
