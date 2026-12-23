// Scarlett Views: looks at the scene without its textures or lighting.
//
// Everything is rebuilt from the depth buffer, so this needs ReShade to have
// depth access. It is a screen-space effect: the lines follow the shape of what
// is on screen, not the game's actual triangles.

#include "ReShade.fxh"

uniform int View <
    ui_type = "combo";
    ui_label = "View";
    ui_items = "Clay (no textures)\0Clay with edges\0Line drawing\0Surface normals\0Depth\0";
> = 0;

uniform float FieldOfView <
    ui_type = "slider";
    ui_label = "Field of view";
    ui_tooltip = "Set to roughly the camera's vertical field of view.";
    ui_min = 20.0; ui_max = 110.0;
> = 50.0;

uniform float EdgeStrength <
    ui_type = "slider";
    ui_label = "Edge strength";
    ui_min = 0.2; ui_max = 4.0;
> = 1.0;

uniform float3 LightDirection <
    ui_type = "slider";
    ui_label = "Light direction";
    ui_min = -1.0; ui_max = 1.0;
> = float3(-0.4, 0.7, -0.6);

float Depth(float2 uv)
{
    return ReShade::GetLinearizedDepth(uv);
}

// Position in view space: x right, y up, z away from the camera.
float3 Position(float2 uv)
{
    float depth = Depth(uv);
    float2 ray = (uv * 2.0 - 1.0) * tan(radians(FieldOfView) * 0.5);
    return float3(ray.x * BUFFER_ASPECT_RATIO, -ray.y, 1.0) * depth;
}

// Takes the nearer-in-depth neighbour on each axis, so that the outline of an
// object doesn't bend the normal of the surface behind it.
float3 Normal(float2 uv)
{
    float2 dx = float2(BUFFER_RCP_WIDTH, 0.0);
    float2 dy = float2(0.0, BUFFER_RCP_HEIGHT);
    float3 centre = Position(uv);

    float3 right = Position(uv + dx) - centre;
    float3 left = centre - Position(uv - dx);
    float3 down = Position(uv + dy) - centre;
    float3 up = centre - Position(uv - dy);

    float3 across = abs(right.z) < abs(left.z) ? right : left;
    float3 along = abs(down.z) < abs(up.z) ? down : up;
    return normalize(cross(across, along));
}

// 1 on a silhouette or a crease, 0 on a flat surface.
float Edge(float2 uv)
{
    float2 dx = float2(BUFFER_RCP_WIDTH, 0.0);
    float2 dy = float2(0.0, BUFFER_RCP_HEIGHT);
    float centre = Depth(uv);

    // How much the depth bends, relative to the distance.
    float bend = abs(Depth(uv - dx) + Depth(uv + dx) - 2.0 * centre)
               + abs(Depth(uv - dy) + Depth(uv + dy) - 2.0 * centre);
    float silhouette = saturate(bend / max(centre, 1e-6) * 40.0 - 0.1);

    float3 normal = Normal(uv);
    float turn = 2.0 - dot(normal, Normal(uv + dx)) - dot(normal, Normal(uv + dy));
    float crease = saturate(turn * 2.0 - 0.15);

    return saturate((silhouette + crease) * EdgeStrength);
}

float3 ScarlettViewPS(float4 position : SV_Position, float2 uv : TEXCOORD) : SV_Target
{
    float depth = Depth(uv);
    bool sky = depth > 0.999;

    if (View == 4)
        return pow(abs(depth), 0.35).xxx;

    if (View == 2)
        return sky ? 1.0.xxx : (1.0 - Edge(uv)).xxx;

    float3 normal = Normal(uv);
    if (View == 3)
        return sky ? 0.0.xxx : normal * float3(0.5, 0.5, -0.5) + 0.5;

    if (sky)
        return float3(0.62, 0.68, 0.76);

    float light = dot(normal, normalize(LightDirection)) * 0.5 + 0.5;
    float3 colour = float3(0.78, 0.76, 0.73) * (0.28 + 0.72 * light);

    if (View == 1)
        colour *= 1.0 - 0.85 * Edge(uv);

    return colour;
}

technique ScarlettViews
{
    pass
    {
        VertexShader = PostProcessVS;
        PixelShader = ScarlettViewPS;
    }
}
