precision highp float;
varying vec2 v_coords;
uniform float alpha;
uniform vec2 size;
uniform vec4 u_seg;
uniform vec4 u_prev;
uniform vec2 u_prev_arc;
uniform float u_half_width;
uniform float u_aa_scale;
uniform vec4 u_color;
uniform vec4 u_arc;

float coverage(vec2 p, vec4 seg, float start) {
    vec2 a = seg.xy;
    vec2 ba = seg.zw - a;
    vec2 pa = p - a;
    float len2 = dot(ba, ba);
    float h = len2 > 0.0 ? clamp(dot(pa, ba) / len2, 0.0, 1.0) : 0.0;
    float d = length(pa - ba * h) - u_half_width;
    float c = clamp(0.5 - d * u_aa_scale, 0.0, 1.0);
    float s = start + h * sqrt(len2);
    if (u_arc.z > 0.0) {
        float m = mod(s, u_arc.y + u_arc.z);
        float e = max(min(m, u_arc.y - m), m - u_arc.y - u_arc.z);
        c *= clamp(e * u_aa_scale + 0.5, 0.0, 1.0);
    }
    if (u_arc.w >= 0.0) {
        c *= clamp((u_arc.w - s) * u_aa_scale + 0.5, 0.0, 1.0);
    }
    return c;
}

void main() {
    vec2 p = v_coords * size;
    float c = coverage(p, u_seg, u_arc.x);
    if (u_prev_arc.x > 0.5) {
        c *= 1.0 - coverage(p, u_prev, u_prev_arc.y);
    }
    gl_FragColor = u_color * c * alpha;
}
