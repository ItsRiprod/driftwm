precision highp float;
varying vec2 v_coords;
uniform float alpha;
uniform vec2 size;
uniform vec4 u_seg;
uniform vec4 u_prev;
uniform float u_has_prev;
uniform float u_half_width;
uniform float u_aa_scale;
uniform vec4 u_color;
uniform vec3 u_dash;

float segment_distance(vec2 p, vec4 seg, out float along) {
    vec2 a = seg.xy;
    vec2 ba = seg.zw - a;
    vec2 pa = p - a;
    float len2 = dot(ba, ba);
    float h = len2 > 0.0 ? clamp(dot(pa, ba) / len2, 0.0, 1.0) : 0.0;
    along = h * sqrt(len2);
    return length(pa - ba * h) - u_half_width;
}

float cover(float d) {
    return clamp(0.5 - d * u_aa_scale, 0.0, 1.0);
}

void main() {
    vec2 p = v_coords * size;
    float along;
    float d = segment_distance(p, u_seg, along);
    float c;
    if (u_has_prev > 0.5) {
        float unused;
        float dp = segment_distance(p, u_prev, unused);
        float before = cover(dp);
        float left = 1.0 - u_color.a * before;
        c = left > 0.0001 ? (cover(min(d, dp)) - before) / left : 0.0;
    } else {
        c = cover(d);
    }
    if (u_dash.y > 0.0) {
        float m = mod(u_dash.z + along, u_dash.x + u_dash.y);
        float e = max(min(m, u_dash.x - m), m - u_dash.x - u_dash.y);
        c *= clamp(e * u_aa_scale + 0.5, 0.0, 1.0);
    }
    gl_FragColor = u_color * c * alpha;
}
