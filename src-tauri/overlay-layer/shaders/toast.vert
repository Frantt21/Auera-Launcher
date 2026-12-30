#version 450

layout(push_constant) uniform Push {
    vec2 origin;
    vec2 size;
    vec2 viewport;
    vec2 backdrop_size;
    vec4 blur;
    float opacity;
} pc;

layout(location = 0) out vec2 uv;
layout(location = 1) out vec2 local;
layout(location = 2) out vec2 panel_size;

void main() {
    const vec2 corners[6] = vec2[6](
        vec2(0.0, 0.0),
        vec2(1.0, 0.0),
        vec2(0.0, 1.0),
        vec2(0.0, 1.0),
        vec2(1.0, 0.0),
        vec2(1.0, 1.0)
    );
    vec2 corner = corners[gl_VertexIndex];
    uv = corner;
    local = corner * pc.size;
    panel_size = pc.size;
    vec2 position = pc.origin + corner * pc.size;
    vec2 ndc = (position / pc.viewport) * 2.0 - 1.0;
    gl_Position = vec4(ndc.x, ndc.y, 0.0, 1.0);
}
