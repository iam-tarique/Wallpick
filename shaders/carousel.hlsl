cbuffer CardUniforms : register(b0) {
    float4 rect;   // x, y, w, h (pixels)
    float4 screen; // screen_w, screen_h, corner_radius, shadow_pad
    float4 style;  // focus (0..1), fade_alpha, hover, unused
    float4 border; // r, g, b, strength
};

Texture2D card_tex : register(t0);
SamplerState card_samp : register(s0);

struct VSOut {
    float4 pos : SV_Position;
    float2 local_px : TEXCOORD0;
};

VSOut VSMain(uint id : SV_VertexID) {
    float2 corner = float2(id & 1, (id >> 1) & 1);
    float pad = screen.w;
    float2 px = rect.xy - pad + corner * (rect.zw + pad * 2.0);
    float2 ndc = (px / screen.xy) * 2.0 - 1.0;
    ndc.y = -ndc.y;

    VSOut o;
    o.pos = float4(ndc, 0.0, 1.0);
    o.local_px = px - rect.xy;
    return o;
}

float sd_round_box(float2 p, float2 half_size, float r) {
    float2 q = abs(p) - (half_size - r);
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

float4 PSMain(VSOut i) : SV_Target {
    float2 half_size = rect.zw * 0.5;
    float2 p = i.local_px - half_size;
    float r = screen.z;
    float focus = style.x;

    float d = sd_round_box(p, half_size, r);
    float card_mask = saturate(0.5 - d);

    float ds = sd_round_box(p - float2(0.0, 10.0), half_size, r);
    float shadow_a = exp(-max(ds, 0.0) * 0.075) * lerp(0.32, 0.55, focus);

    float2 uv = saturate(i.local_px / rect.zw);
    float3 col = card_tex.Sample(card_samp, uv).rgb;

    float rim_w = lerp(2.0, 3.8, focus);
    float rim = smoothstep(-rim_w, -rim_w + 1.2, d) * card_mask;
    float rim_a = lerp(0.14, 0.96, focus) * border.a;
    col = lerp(col, border.rgb, rim * rim_a);

    float ca = card_mask;
    float out_a = ca + shadow_a * (1.0 - ca);
    return float4(col * ca, out_a);
}