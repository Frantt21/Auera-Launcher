use std::collections::HashMap;
use std::ffi::c_void;

use windows::core::{BOOL, Interface};
use windows::Win32::Foundation::TRUE;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM_SRGB, DXGI_FORMAT_R8G8B8A8_UNORM,
    DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::IDXGISwapChain;

use crate::common::{layout_panels, Toast};

const VERTEX_CSO: &[u8] = include_bytes!("../shaders/toast_vs.cso");
const PIXEL_CSO: &[u8] = include_bytes!("../shaders/toast_ps.cso");

struct Target {
    raw: usize,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
    view: ID3D11RenderTargetView,
}

struct ToastTexture {
    id: u64,
    width: u32,
    height: u32,
    srgb: bool,
    opacity: f32,
    _texture: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
}

pub struct DxRenderer {
    device_raw: usize,
    context_raw: usize,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    vertex_shader: ID3D11VertexShader,
    pixel_shader: ID3D11PixelShader,
    constant_buffer: ID3D11Buffer,
    rasterizer: ID3D11RasterizerState,
    blend: ID3D11BlendState,
    depth_stencil: ID3D11DepthStencilState,
    sampler: ID3D11SamplerState,
    targets: HashMap<usize, Target>,
    textures: [Option<ToastTexture>; 2],
}

struct SavedState {
    input_layout: Option<ID3D11InputLayout>,
    topology: windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY,
    vertex_shader: Option<ID3D11VertexShader>,
    geometry_shader: Option<ID3D11GeometryShader>,
    hull_shader: Option<ID3D11HullShader>,
    domain_shader: Option<ID3D11DomainShader>,
    pixel_shader: Option<ID3D11PixelShader>,
    vs_cb0: Option<ID3D11Buffer>,
    ps_srv0: Option<ID3D11ShaderResourceView>,
    ps_sampler0: Option<ID3D11SamplerState>,
    rasterizer: Option<ID3D11RasterizerState>,
    viewports: Vec<D3D11_VIEWPORT>,
    render_targets: [Option<ID3D11RenderTargetView>; 8],
    depth_stencil_view: Option<ID3D11DepthStencilView>,
    blend: Option<ID3D11BlendState>,
    blend_factor: [f32; 4],
    sample_mask: u32,
    depth_stencil: Option<ID3D11DepthStencilState>,
    stencil_ref: u32,
    predicate: Option<ID3D11Predicate>,
    predicate_value: bool,
}

impl DxRenderer {
    pub unsafe fn new(
        device: ID3D11Device,
        context: ID3D11DeviceContext,
    ) -> Result<Self, String> {
        let mut vertex_shader = None;
        device
            .CreateVertexShader(VERTEX_CSO, None::<&ID3D11ClassLinkage>, Some(&mut vertex_shader))
            .map_err(|error| format!("vertex shader: {error}"))?;
        let vertex_shader = vertex_shader.ok_or("vertex shader vacío")?;

        let mut pixel_shader = None;
        device
            .CreatePixelShader(PIXEL_CSO, None::<&ID3D11ClassLinkage>, Some(&mut pixel_shader))
            .map_err(|error| format!("pixel shader: {error}"))?;
        let pixel_shader = pixel_shader.ok_or("pixel shader vacío")?;

        let buffer_desc = D3D11_BUFFER_DESC {
            ByteWidth: 32,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
            StructureByteStride: 0,
        };
        let mut constant_buffer = None;
        device
            .CreateBuffer(&buffer_desc, None, Some(&mut constant_buffer))
            .map_err(|error| format!("constant buffer: {error}"))?;
        let constant_buffer = constant_buffer.ok_or("constant buffer vacío")?;

        let rasterizer_desc = D3D11_RASTERIZER_DESC {
            FillMode: D3D11_FILL_SOLID,
            CullMode: D3D11_CULL_NONE,
            FrontCounterClockwise: BOOL(0),
            DepthBias: 0,
            DepthBiasClamp: 0.0,
            SlopeScaledDepthBias: 0.0,
            DepthClipEnable: TRUE,
            ScissorEnable: BOOL(0),
            MultisampleEnable: BOOL(0),
            AntialiasedLineEnable: BOOL(0),
        };
        let mut rasterizer = None;
        device
            .CreateRasterizerState(&rasterizer_desc, Some(&mut rasterizer))
            .map_err(|error| format!("rasterizer state: {error}"))?;
        let rasterizer = rasterizer.ok_or("rasterizer state vacío")?;

        let mut blend_desc = D3D11_BLEND_DESC::default();
        blend_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: TRUE,
            SrcBlend: D3D11_BLEND_SRC_ALPHA,
            DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D11_BLEND_OP_ADD,
            SrcBlendAlpha: D3D11_BLEND_ONE,
            DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOpAlpha: D3D11_BLEND_OP_ADD,
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
        };
        let mut blend = None;
        device
            .CreateBlendState(&blend_desc, Some(&mut blend))
            .map_err(|error| format!("blend state: {error}"))?;
        let blend = blend.ok_or("blend state vacío")?;

        let depth_desc = D3D11_DEPTH_STENCIL_DESC {
            DepthEnable: BOOL(0),
            DepthWriteMask: D3D11_DEPTH_WRITE_MASK_ZERO,
            DepthFunc: D3D11_COMPARISON_ALWAYS,
            StencilEnable: BOOL(0),
            StencilReadMask: 0xFF,
            StencilWriteMask: 0xFF,
            FrontFace: D3D11_DEPTH_STENCILOP_DESC {
                StencilFailOp: D3D11_STENCIL_OP_KEEP,
                StencilDepthFailOp: D3D11_STENCIL_OP_KEEP,
                StencilPassOp: D3D11_STENCIL_OP_KEEP,
                StencilFunc: D3D11_COMPARISON_ALWAYS,
            },
            BackFace: D3D11_DEPTH_STENCILOP_DESC {
                StencilFailOp: D3D11_STENCIL_OP_KEEP,
                StencilDepthFailOp: D3D11_STENCIL_OP_KEEP,
                StencilPassOp: D3D11_STENCIL_OP_KEEP,
                StencilFunc: D3D11_COMPARISON_ALWAYS,
            },
        };
        let mut depth_stencil = None;
        device
            .CreateDepthStencilState(&depth_desc, Some(&mut depth_stencil))
            .map_err(|error| format!("depth state: {error}"))?;
        let depth_stencil = depth_stencil.ok_or("depth state vacío")?;

        let sampler_desc = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT,
            AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            MipLODBias: 0.0,
            MaxAnisotropy: 1,
            ComparisonFunc: D3D11_COMPARISON_NEVER,
            BorderColor: [0.0; 4],
            MinLOD: 0.0,
            MaxLOD: f32::MAX,
        };
        let mut sampler = None;
        device
            .CreateSamplerState(&sampler_desc, Some(&mut sampler))
            .map_err(|error| format!("sampler state: {error}"))?;
        let sampler = sampler.ok_or("sampler state vacío")?;

        Ok(Self {
            device_raw: Interface::as_raw(&device) as usize,
            context_raw: Interface::as_raw(&context) as usize,
            device,
            context,
            vertex_shader,
            pixel_shader,
            constant_buffer,
            rasterizer,
            blend,
            depth_stencil,
            sampler,
            targets: HashMap::new(),
            textures: [None, None],
        })
    }

    pub fn matches(&self, device: &ID3D11Device, context: &ID3D11DeviceContext) -> bool {
        self.device_raw == (Interface::as_raw(device) as usize)
            && self.context_raw == (Interface::as_raw(context) as usize)
    }

    pub unsafe fn draw(
        &mut self,
        swapchain: &IDXGISwapChain,
        panels: &[Toast],
    ) -> Result<(), String> {
        if panels.is_empty() {
            return Ok(());
        }
        let texture: ID3D11Texture2D = swapchain
            .GetBuffer(0)
            .map_err(|error| format!("backbuffer: {error}"))?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        texture.GetDesc(&mut desc);
        if desc.Width == 0 || desc.Height == 0 {
            return Err("backbuffer vacío".into());
        }

        let target_key = Interface::as_raw(swapchain) as usize;
        let texture_raw = Interface::as_raw(&texture) as usize;
        let needs_target = self
            .targets
            .get(&target_key)
            .map(|target| {
                target.raw != texture_raw
                    || target.width != desc.Width
                    || target.height != desc.Height
                    || target.format != desc.Format
            })
            .unwrap_or(true);
        if needs_target {
            let mut view = None;
            self.device
                .CreateRenderTargetView(&texture, None, Some(&mut view))
                .map_err(|error| format!("render target: {error}"))?;
            let view = view.ok_or("render target vacío")?;
            self.targets.insert(
                target_key,
                Target {
                    raw: texture_raw,
                    width: desc.Width,
                    height: desc.Height,
                    format: desc.Format,
                    view,
                },
            );
        }
        let target = self.targets.get(&target_key).ok_or("render target perdido")?;
        let rtv = target.view.clone();
        let width = target.width;
        let height = target.height;
        let format = target.format;

        let srgb = matches!(
            format,
            DXGI_FORMAT_R8G8B8A8_UNORM_SRGB | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB
        );
        let positioned = layout_panels(panels, width as f32, height as f32);
        if positioned.is_empty() {
            return Ok(());
        }
        let mut draw_items: Vec<(ID3D11ShaderResourceView, [f32; 8])> =
            Vec::with_capacity(positioned.len());
        for panel in &positioned {
            let toast = &panel.toast;
            if toast.width == 0 || toast.height == 0 || toast.data.is_empty() {
                continue;
            }
            let slot = toast.slot.min(1);
            let opacity = (panel.opacity.clamp(0.0, 1.0) * 128.0).round() / 128.0;
            let needs_texture = self
                .textures[slot]
                .as_ref()
                .map(|texture| {
                    texture.id != toast.id
                        || texture.width != toast.width
                        || texture.height != toast.height
                        || texture.srgb != srgb
                        || (texture.opacity - opacity).abs() > 0.0001
                })
                .unwrap_or(true);
            if needs_texture {
                let texture = self.create_toast_texture(toast, srgb, opacity)?;
                self.textures[slot] = Some(texture);
            }
            let srv = self
                .textures[slot]
                .as_ref()
                .map(|texture| texture.view.clone())
                .ok_or("textura perdida")?;
            let params: [f32; 8] = [
                panel.x,
                panel.y,
                toast.width as f32,
                toast.height as f32,
                width as f32,
                height as f32,
                0.0,
                0.0,
            ];
            draw_items.push((srv, params));
        }
        if draw_items.is_empty() {
            return Ok(());
        }

        let saved = SavedState::capture(&self.context);
        let result = (|| -> Result<(), String> {
            self.context
                .IASetInputLayout(None::<&ID3D11InputLayout>);
            self.context
                .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            self.context.VSSetShader(Some(&self.vertex_shader), None);
            self.context
                .GSSetShader(None::<&ID3D11GeometryShader>, None);
            self.context
                .HSSetShader(None::<&ID3D11HullShader>, None);
            self.context
                .DSSetShader(None::<&ID3D11DomainShader>, None);
            self.context.PSSetShader(Some(&self.pixel_shader), None);

            let cb = [Some(self.constant_buffer.clone())];
            self.context.VSSetConstantBuffers(0, Some(&cb));
            let sampler = [Some(self.sampler.clone())];
            self.context.PSSetSamplers(0, Some(&sampler));

            self.context.RSSetState(&self.rasterizer);
            let viewport = [D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: width as f32,
                Height: height as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            }];
            self.context.RSSetViewports(Some(&viewport));

            let rtvs = [Some(rtv)];
            self.context.OMSetRenderTargets(
                Some(&rtvs),
                None::<&ID3D11DepthStencilView>,
            );
            self.context.OMSetBlendState(&self.blend, None, u32::MAX);
            self.context
                .OMSetDepthStencilState(&self.depth_stencil, 0);
            self.context
                .SetPredication(None::<&ID3D11Predicate>, false);

            for (srv, params) in &draw_items {
                self.context.UpdateSubresource(
                    &self.constant_buffer,
                    0,
                    None,
                    params.as_ptr() as *const c_void,
                    0,
                    0,
                );
                let srv_slots = [Some(srv.clone())];
                self.context.PSSetShaderResources(0, Some(&srv_slots));
                self.context.Draw(4, 0);
            }
            Ok(())
        })();
        saved.restore(&self.context);
        result
    }

    unsafe fn create_toast_texture(
        &self,
        toast: &Toast,
        srgb: bool,
        opacity: f32,
    ) -> Result<ToastTexture, String> {
        let format = if srgb {
            DXGI_FORMAT_R8G8B8A8_UNORM_SRGB
        } else {
            DXGI_FORMAT_R8G8B8A8_UNORM
        };
        let desc = D3D11_TEXTURE2D_DESC {
            Width: toast.width,
            Height: toast.height,
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let faded = (opacity < 0.999).then(|| {
            let mut data = (*toast.data).clone();
            for pixel in data.chunks_exact_mut(4) {
                pixel[3] = (pixel[3] as f32 * opacity).round() as u8;
            }
            data
        });
        let bytes = faded.as_deref().unwrap_or(toast.data.as_slice());
        let initial = D3D11_SUBRESOURCE_DATA {
            pSysMem: bytes.as_ptr() as *const c_void,
            SysMemPitch: toast.width * 4,
            SysMemSlicePitch: 0,
        };
        let mut texture = None;
        self.device
            .CreateTexture2D(&desc, Some(&initial), Some(&mut texture))
            .map_err(|error| format!("textura toast: {error}"))?;
        let texture = texture.ok_or("textura toast vacía")?;
        let mut view = None;
        self.device
            .CreateShaderResourceView(&texture, None, Some(&mut view))
            .map_err(|error| format!("vista toast: {error}"))?;
        let view = view.ok_or("vista toast vacía")?;
        Ok(ToastTexture {
            id: toast.id,
            width: toast.width,
            height: toast.height,
            srgb,
            opacity,
            _texture: texture,
            view,
        })
    }
}

impl SavedState {
    unsafe fn capture(context: &ID3D11DeviceContext) -> Self {
        let input_layout = context.IAGetInputLayout().ok();
        let topology = context.IAGetPrimitiveTopology();

        let mut vertex_shader = None;
        context.VSGetShader(&mut vertex_shader, None, None);
        let mut geometry_shader = None;
        context.GSGetShader(&mut geometry_shader, None, None);
        let mut hull_shader = None;
        context.HSGetShader(&mut hull_shader, None, None);
        let mut domain_shader = None;
        context.DSGetShader(&mut domain_shader, None, None);
        let mut pixel_shader = None;
        context.PSGetShader(&mut pixel_shader, None, None);

        let mut vs_cb = [None];
        context.VSGetConstantBuffers(0, Some(&mut vs_cb));
        let mut ps_srv = [None];
        context.PSGetShaderResources(0, Some(&mut ps_srv));
        let mut ps_sampler = [None];
        context.PSGetSamplers(0, Some(&mut ps_sampler));

        let rasterizer = context.RSGetState().ok();

        let mut viewport_count = 0u32;
        context.RSGetViewports(&mut viewport_count, None);
        let mut viewports = Vec::new();
        if viewport_count > 0 {
            let count = viewport_count.min(16) as usize;
            viewports.resize(count, D3D11_VIEWPORT::default());
            let mut actual = count as u32;
            context.RSGetViewports(&mut actual, Some(viewports.as_mut_ptr()));
            viewports.truncate(actual as usize);
        }

        let mut render_targets: [Option<ID3D11RenderTargetView>; 8] = Default::default();
        let mut depth_stencil_view = None;
        context.OMGetRenderTargets(Some(&mut render_targets), Some(&mut depth_stencil_view));

        let mut blend = None;
        let mut blend_factor = [0.0f32; 4];
        let mut sample_mask = 0u32;
        context.OMGetBlendState(Some(&mut blend), Some(&mut blend_factor), Some(&mut sample_mask));

        let mut depth_stencil = None;
        let mut stencil_ref = 0u32;
        context.OMGetDepthStencilState(Some(&mut depth_stencil), Some(&mut stencil_ref));

        let mut predicate = None;
        let mut predicate_value = BOOL(0);
        context.GetPredication(Some(&mut predicate), Some(&mut predicate_value));

        Self {
            input_layout,
            topology,
            vertex_shader,
            geometry_shader,
            hull_shader,
            domain_shader,
            pixel_shader,
            vs_cb0: vs_cb[0].take(),
            ps_srv0: ps_srv[0].take(),
            ps_sampler0: ps_sampler[0].take(),
            rasterizer,
            viewports,
            render_targets,
            depth_stencil_view,
            blend,
            blend_factor,
            sample_mask,
            depth_stencil,
            stencil_ref,
            predicate,
            predicate_value: predicate_value.as_bool(),
        }
    }

    unsafe fn restore(self, context: &ID3D11DeviceContext) {
        context.IASetInputLayout(self.input_layout.as_ref());
        context.IASetPrimitiveTopology(self.topology);
        context.VSSetShader(self.vertex_shader.as_ref(), None);
        context.GSSetShader(self.geometry_shader.as_ref(), None);
        context.HSSetShader(self.hull_shader.as_ref(), None);
        context.DSSetShader(self.domain_shader.as_ref(), None);
        context.PSSetShader(self.pixel_shader.as_ref(), None);

        let cb = [self.vs_cb0];
        context.VSSetConstantBuffers(0, Some(&cb));
        let srv = [self.ps_srv0];
        context.PSSetShaderResources(0, Some(&srv));
        let sampler = [self.ps_sampler0];
        context.PSSetSamplers(0, Some(&sampler));

        context.RSSetState(self.rasterizer.as_ref());
        if !self.viewports.is_empty() {
            context.RSSetViewports(Some(&self.viewports));
        } else {
            context.RSSetViewports(None);
        }
        context.OMSetRenderTargets(
            Some(&self.render_targets),
            self.depth_stencil_view.as_ref(),
        );
        context.OMSetBlendState(
            self.blend.as_ref(),
            Some(&self.blend_factor),
            self.sample_mask,
        );
        context.OMSetDepthStencilState(self.depth_stencil.as_ref(), self.stencil_ref);
        context.SetPredication(self.predicate.as_ref(), self.predicate_value);
    }
}

pub unsafe fn extract_device(
    swapchain: &IDXGISwapChain,
) -> Result<(ID3D11Device, ID3D11DeviceContext), String> {
    let texture: ID3D11Texture2D = swapchain
        .GetBuffer(0)
        .map_err(|error| format!("backbuffer: {error}"))?;
    let device = texture
        .GetDevice()
        .map_err(|error| format!("device: {error}"))?;
    let context = device
        .GetImmediateContext()
        .map_err(|error| format!("context: {error}"))?;
    Ok((device, context))
}

