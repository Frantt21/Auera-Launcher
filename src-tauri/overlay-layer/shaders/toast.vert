#version 450

layout(push_constant) uniform Push {
    vec2 origin;
    vec2 size;
    vec2 viewport;
} pc;

layout(location = 0) out vec2 uv;

void main() {
    vec2 corner = vec2(float((gl_VertexIndex << 1) & 2), float(gl_VertexIndex & 2));
    uv = corner;
    vec2 position = pc.origin + corner * pc.size;
    vec2 ndc = (position / pc.viewport) * 2.0 - 1.0;
    gl_Position = vec4(ndc.x, ndc.y, 0.0, 1.0);
}
