// An outline vertex in xy and its glyph's origin on the baseline in zw, in logical pixels.
attribute vec4 a_glyph;
uniform vec4 u_transform;
uniform vec2 u_pixel_scale;
#ifdef FRINGE
// Offset along the outline normal (inner vertices inward), and coverage.
attribute vec3 a_edge;
uniform float u_embolden;
varying PAINT_PRECISION float v_coverage;
#endif
varying PAINT_PRECISION float v_logical_y;
void main() {
    // Snap each glyph's insertion origin/baseline, not individual outline
    // vertices. Curves retain their shape while scrolling and changing density.
    vec2 origin = a_glyph.zw + u_transform.zw;
    origin = floor(origin * u_pixel_scale + vec2(0.5)) / u_pixel_scale;
    vec2 position = origin + a_glyph.xy;
#ifdef FRINGE
    // Single-sample targets get a narrow analytic boundary fringe. Moving both its sides
    // outward by u_embolden physical pixels thickens small text's stems. With MSAA the
    // original outline is used: inward offsets can fold thin stems.
    vec2 normal = a_edge.xy * (a_edge.z > 0.5 ? -2.0 : 2.0);
    position += (a_edge.xy * 0.5 + normal * u_embolden) / u_pixel_scale;
    v_coverage = a_edge.z;
#endif
#ifdef PROBE_PERSPECTIVE
    gl_Position = projectCard(position);
#else
    gl_Position = vec4(position.x / 960.0 - 1.0, 1.0 - position.y / 540.0, 0.0, 1.0);
#endif
    v_logical_y = position.y;
}
