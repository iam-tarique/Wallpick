use std::ffi::c_void;

use windows::core::{Interface, HRESULT, PCSTR};
use windows::Win32::Foundation::{BOOL, HMODULE};
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCompile, D3DCOMPILE_OPTIMIZATION_LEVEL3};
use windows::Win32::Graphics::Direct3D::{
    ID3DBlob, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGIFactory2};

const HR_DXGI_STATUS_OCCLUDED: HRESULT = HRESULT(0x087A_0001u32 as i32);
const HR_DXGI_ERROR_DEVICE_REMOVED: HRESULT = HRESULT(0x887A_0005u32 as i32);
const HR_DXGI_ERROR_DEVICE_HUNG: HRESULT = HRESULT(0x887A_0006u32 as i32);
const HR_DXGI_ERROR_DEVICE_RESET: HRESULT = HRESULT(0x887A_0007u32 as i32);
const HR_DXGI_ERROR_DRIVER_INTERNAL: HRESULT = HRESULT(0x887A_0020u32 as i32);

pub fn is_occluded(hr: HRESULT) -> bool {
    hr == HR_DXGI_STATUS_OCCLUDED
}

pub fn is_device_lost(hr: HRESULT) -> bool {
    hr == HR_DXGI_ERROR_DEVICE_REMOVED
        || hr == HR_DXGI_ERROR_DEVICE_HUNG
        || hr == HR_DXGI_ERROR_DEVICE_RESET
        || hr == HR_DXGI_ERROR_DRIVER_INTERNAL
}

pub struct D3dCore {
    pub device: ID3D11Device,
    pub ctx: ID3D11DeviceContext,
    pub dxgi_dev: IDXGIDevice,
    pub factory: IDXGIFactory2,
}

pub unsafe fn create_device() -> Result<D3dCore, String> {
    let mut device: Option<ID3D11Device> = None;
    let mut ctx: Option<ID3D11DeviceContext> = None;

    let hw_res = D3D11CreateDevice(
        None,
        D3D_DRIVER_TYPE_HARDWARE,
        HMODULE::default(),
        D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        Some(&[D3D_FEATURE_LEVEL_11_0]),
        D3D11_SDK_VERSION,
        Some(&mut device),
        None,
        Some(&mut ctx),
    );

    if hw_res.is_err() {
        device = None;
        ctx = None;
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_WARP,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&[D3D_FEATURE_LEVEL_11_0]),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut ctx),
        )
        .map_err(|e| format!("D3D11CreateDevice(HW+WARP): {e}"))?;
    }

    let device = device.ok_or_else(|| "D3D11CreateDevice returned null device".to_string())?;
    let ctx = ctx.ok_or_else(|| "D3D11CreateDevice returned null context".to_string())?;
    let dxgi_dev: IDXGIDevice = device.cast().map_err(|e| format!("cast IDXGIDevice: {e}"))?;
    let adapter = dxgi_dev.GetAdapter().map_err(|e| format!("GetAdapter: {e}"))?;
    let factory: IDXGIFactory2 = adapter
        .GetParent()
        .map_err(|e| format!("GetParent IDXGIFactory2: {e}"))?;
    Ok(D3dCore {
        device,
        ctx,
        dxgi_dev,
        factory,
    })
}

pub unsafe fn compile_shader(src: &str, entry: PCSTR, target: PCSTR) -> Result<Vec<u8>, String> {
    let mut blob: Option<ID3DBlob> = None;
    let mut err: Option<ID3DBlob> = None;
    let res = D3DCompile(
        src.as_ptr() as *const c_void,
        src.len(),
        None,
        None,
        None,
        entry,
        target,
        D3DCOMPILE_OPTIMIZATION_LEVEL3,
        0,
        &mut blob,
        Some(&mut err),
    );
    if let Err(e) = res {
        let msg = err
            .map(|b| {
                let s = std::slice::from_raw_parts(
                    b.GetBufferPointer() as *const u8,
                    b.GetBufferSize(),
                );
                String::from_utf8_lossy(s).into_owned()
            })
            .unwrap_or_default();
        return Err(format!("D3DCompile ({e}): {msg}"));
    }
    let blob = blob.unwrap();
    let bytes = std::slice::from_raw_parts(
        blob.GetBufferPointer() as *const u8,
        blob.GetBufferSize(),
    );
    Ok(bytes.to_vec())
}

pub unsafe fn create_texture_srv(
    device: &ID3D11Device,
    w: u32,
    h: u32,
    rgba: &[u8],
) -> Result<ID3D11ShaderResourceView, String> {
    if w == 0 || h == 0 {
        return Err("invalid zero-dimension texture".into());
    }
    let expected = (w as usize)
        .checked_mul(h as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "texture dimensions overflow".to_string())?;
    if rgba.len() < expected {
        return Err(format!(
            "texture buffer too small: got {}, need {}",
            rgba.len(),
            expected
        ));
    }

    let desc = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_IMMUTABLE,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let init = D3D11_SUBRESOURCE_DATA {
        pSysMem: rgba.as_ptr() as *const c_void,
        SysMemPitch: w * 4,
        SysMemSlicePitch: 0,
    };
    let mut tex: Option<ID3D11Texture2D> = None;
    device
        .CreateTexture2D(&desc, Some(&init), Some(&mut tex))
        .map_err(|e| format!("CreateTexture2D({w}x{h}): {e}"))?;
    let tex = tex.unwrap();
    let mut srv: Option<ID3D11ShaderResourceView> = None;
    device
        .CreateShaderResourceView(&tex, None, Some(&mut srv))
        .map_err(|e| format!("CreateShaderResourceView: {e}"))?;
    Ok(srv.unwrap())
}

pub unsafe fn create_constant_buffer<T>(device: &ID3D11Device) -> Result<ID3D11Buffer, String> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: std::mem::size_of::<T>() as u32,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        MiscFlags: 0,
        StructureByteStride: 0,
    };
    let mut cb: Option<ID3D11Buffer> = None;
    device
        .CreateBuffer(&desc, None, Some(&mut cb))
        .map_err(|e| format!("CreateBuffer: {e}"))?;
    Ok(cb.unwrap())
}

pub unsafe fn create_cull_none_rasterizer(
    device: &ID3D11Device,
) -> Result<ID3D11RasterizerState, String> {
    let desc = D3D11_RASTERIZER_DESC {
        FillMode: D3D11_FILL_SOLID,
        CullMode: D3D11_CULL_NONE,
        FrontCounterClockwise: BOOL(0),
        DepthBias: 0,
        DepthBiasClamp: 0.0,
        SlopeScaledDepthBias: 0.0,
        DepthClipEnable: BOOL(1),
        ScissorEnable: BOOL(0),
        MultisampleEnable: BOOL(0),
        AntialiasedLineEnable: BOOL(0),
    };
    let mut rs: Option<ID3D11RasterizerState> = None;
    device
        .CreateRasterizerState(&desc, Some(&mut rs))
        .map_err(|e| format!("CreateRasterizerState: {e}"))?;
    Ok(rs.unwrap())
}

pub unsafe fn create_cull_none_scissor_rasterizer(
    device: &ID3D11Device,
) -> Result<ID3D11RasterizerState, String> {
    let desc = D3D11_RASTERIZER_DESC {
        FillMode: D3D11_FILL_SOLID,
        CullMode: D3D11_CULL_NONE,
        FrontCounterClockwise: BOOL(0),
        DepthBias: 0,
        DepthBiasClamp: 0.0,
        SlopeScaledDepthBias: 0.0,
        DepthClipEnable: BOOL(1),
        ScissorEnable: BOOL(1),
        MultisampleEnable: BOOL(0),
        AntialiasedLineEnable: BOOL(0),
    };
    let mut rs: Option<ID3D11RasterizerState> = None;
    device
        .CreateRasterizerState(&desc, Some(&mut rs))
        .map_err(|e| format!("CreateRasterizerState(scissor): {e}"))?;
    Ok(rs.unwrap())
}

pub unsafe fn create_sampler(
    device: &ID3D11Device,
    filter: D3D11_FILTER,
) -> Result<ID3D11SamplerState, String> {
    let desc = D3D11_SAMPLER_DESC {
        Filter: filter,
        AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
        MipLODBias: 0.0,
        MaxAnisotropy: 1,
        ComparisonFunc: D3D11_COMPARISON_NEVER,
        BorderColor: [0.0; 4],
        MinLOD: 0.0,
        MaxLOD: D3D11_FLOAT32_MAX,
    };
    let mut samp: Option<ID3D11SamplerState> = None;
    device
        .CreateSamplerState(&desc, Some(&mut samp))
        .map_err(|e| format!("CreateSamplerState: {e}"))?;
    Ok(samp.unwrap())
}

pub unsafe fn create_premultiplied_blend(
    device: &ID3D11Device,
) -> Result<ID3D11BlendState, String> {
    let mut desc = D3D11_BLEND_DESC::default();
    desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
        BlendEnable: BOOL(1),
        SrcBlend: D3D11_BLEND_ONE,
        DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
        BlendOp: D3D11_BLEND_OP_ADD,
        SrcBlendAlpha: D3D11_BLEND_ONE,
        DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
        BlendOpAlpha: D3D11_BLEND_OP_ADD,
        RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
    };
    let mut bs: Option<ID3D11BlendState> = None;
    device
        .CreateBlendState(&desc, Some(&mut bs))
        .map_err(|e| format!("CreateBlendState: {e}"))?;
    Ok(bs.unwrap())
}