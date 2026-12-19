cbuffer Params : register(b0) {
    float2 origin;
    float2 size;
    float2 viewport;
    float2 padding;
};

Texture2D toast_texture : register(t0);
SamplerState toast_sampler : register(s0);

struct VSOut {
    float4 position : SV_POSITION;
    float2 uv : TEXCOORD0;
};

VSOut VSMain(uint id : SV_VertexID) {
    float2 corners[4] = {
        float2(0.0, 0.0),
        float2(1.0, 0.0),
        float2(0.0, 1.0),
        float2(1.0, 1.0)
    };
    float2 uv = corners[id];
    float2 pixel = origin + uv * size;
    float2 ndc = float2(
        pixel.x / viewport.x * 2.0 - 1.0,
        1.0 - pixel.y / viewport.y * 2.0
    );
    VSOut output;
    output.position = float4(ndc, 0.0, 1.0);
    output.uv = uv;
    return output;
}

float4 PSMain(VSOut input) : SV_TARGET {
    return toast_texture.Sample(toast_sampler, input.uv);
}
