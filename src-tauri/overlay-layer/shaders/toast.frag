#version 450

layout(location = 0) in vec2 uv;
layout(location = 1) in vec2 local;
layout(location = 2) in vec2 panel_size;
layout(set = 0, binding = 0) uniform sampler2D toast_texture;
layout(set = 0, binding = 1) uniform sampler2D backdrop_texture;

layout(push_constant) uniform Push {
    vec2 origin;
    vec2 size;
    vec2 viewport;
    vec2 backdrop_size;
    vec4 blur;
    float opacity;
} pc;

layout(location = 0) out vec4 color;

float rounded_distance(vec2 point, vec2 size, float radius) {
    vec2 half_size = size * 0.5;
    vec2 q = abs(point - half_size) - (half_size - vec2(radius));
    return length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - radius;
}

void main() {
    vec4 toast = texture(toast_texture, uv);
    if (pc.blur.z > 0.5) {
        vec2 backdrop_uv = (local + vec2(pc.blur.y)) / pc.backdrop_size;
        vec2 step_uv = vec2(1.0) / pc.backdrop_size;
        float spacing = max(pc.blur.x, 1.0) * 0.5;
        vec3 backdrop = vec3(0.0, 0.0, 0.0);
        if (pc.blur.w > 0.5) {
            vec3 sum = vec3(0.0);
            float weights = 0.0;
            for (int y = -2; y <= 2; y++) {
                for (int x = -2; x <= 2; x++) {
                    float weight = exp(-0.5 * float(x * x + y * y));
                    vec2 offset = vec2(float(x), float(y)) * spacing * step_uv;
                    sum += texture(backdrop_texture, backdrop_uv + offset).rgb * weight;
                    weights += weight;
                }
            }
            backdrop = sum / weights;
            backdrop *= 0.592;
        }
        float distance = rounded_distance(local, panel_size, pc.blur.x);
        float mask = 1.0 - smoothstep(-0.75, 0.75, distance);
        color = vec4(mix(backdrop, toast.rgb, toast.a), mask * pc.opacity);
        return;
    }
    color = vec4(toast.rgb, toast.a * pc.opacity);
}
