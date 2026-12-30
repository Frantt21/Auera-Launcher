use ash::vk;

use crate::common::{layout_panels, Toast};

const VERTEX_SPV: &[u8] = include_bytes!("../shaders/toast.vert.spv");
const FRAGMENT_SPV: &[u8] = include_bytes!("../shaders/toast.frag.spv");

#[repr(C)]
struct PushConstants {
    origin: [f32; 2],
    size: [f32; 2],
    viewport: [f32; 2],
    backdrop_size: [f32; 2],
    blur: [f32; 4],
    opacity: f32,
    _padding: [f32; 3],
}

struct Texture {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
}

struct Backdrop {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    width: u32,
    height: u32,
    ready: bool,
}

struct PendingTexture {
    image: vk::Image,
    staging: vk::Buffer,
    staging_memory: vk::DeviceMemory,
}

pub struct OverlayRenderer {
    render_pass: vk::RenderPass,
    pipeline_layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    descriptor_layout: vk::DescriptorSetLayout,
    descriptor_pool: vk::DescriptorPool,
    descriptor_sets: [vk::DescriptorSet; 2],
    sampler: vk::Sampler,
    swapchain_images: Vec<vk::Image>,
    image_views: Vec<vk::ImageView>,
    framebuffers: Vec<vk::Framebuffer>,
    command_pool: vk::CommandPool,
    queue_family: u32,
    fence: vk::Fence,
    extent: vk::Extent2D,
    can_capture: bool,
    textures: [Option<Texture>; 2],
    texture_ids: [u64; 2],
    backdrops: [Option<Backdrop>; 2],
    texture_format: vk::Format,
    memory_properties: vk::PhysicalDeviceMemoryProperties,
}

impl OverlayRenderer {
    pub unsafe fn new(
        device: &ash::Device,
        format: vk::Format,
        extent: vk::Extent2D,
        images: &[vk::Image],
        queue_family: u32,
        memory_properties: vk::PhysicalDeviceMemoryProperties,
        can_capture: bool,
    ) -> Result<Self, String> {
        let attachment = vk::AttachmentDescription {
            format,
            samples: vk::SampleCountFlags::TYPE_1,
            load_op: vk::AttachmentLoadOp::LOAD,
            store_op: vk::AttachmentStoreOp::STORE,
            stencil_load_op: vk::AttachmentLoadOp::DONT_CARE,
            stencil_store_op: vk::AttachmentStoreOp::DONT_CARE,
            initial_layout: vk::ImageLayout::PRESENT_SRC_KHR,
            final_layout: vk::ImageLayout::PRESENT_SRC_KHR,
            ..Default::default()
        };
        let reference = vk::AttachmentReference {
            attachment: 0,
            layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
        };
        let subpass = vk::SubpassDescription {
            pipeline_bind_point: vk::PipelineBindPoint::GRAPHICS,
            color_attachment_count: 1,
            p_color_attachments: &reference,
            ..Default::default()
        };
        let dependencies = [
            vk::SubpassDependency {
                src_subpass: vk::SUBPASS_EXTERNAL,
                dst_subpass: 0,
                src_stage_mask: vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                dst_stage_mask: vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                dst_access_mask: vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
                ..Default::default()
            },
            vk::SubpassDependency {
                src_subpass: 0,
                dst_subpass: vk::SUBPASS_EXTERNAL,
                src_stage_mask: vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                dst_stage_mask: vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                src_access_mask: vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
                ..Default::default()
            },
        ];
        let render_pass_info = vk::RenderPassCreateInfo {
            attachment_count: 1,
            p_attachments: &attachment,
            subpass_count: 1,
            p_subpasses: &subpass,
            dependency_count: dependencies.len() as u32,
            p_dependencies: dependencies.as_ptr(),
            ..Default::default()
        };
        let render_pass = device
            .create_render_pass(&render_pass_info, None)
            .map_err(|error| format!("render pass: {error}"))?;

        let bindings = [
            vk::DescriptorSetLayoutBinding {
                binding: 0,
                descriptor_type: vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
                descriptor_count: 1,
                stage_flags: vk::ShaderStageFlags::FRAGMENT,
                ..Default::default()
            },
            vk::DescriptorSetLayoutBinding {
                binding: 1,
                descriptor_type: vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
                descriptor_count: 1,
                stage_flags: vk::ShaderStageFlags::FRAGMENT,
                ..Default::default()
            },
        ];
        let descriptor_layout_info = vk::DescriptorSetLayoutCreateInfo {
            binding_count: bindings.len() as u32,
            p_bindings: bindings.as_ptr(),
            ..Default::default()
        };
        let descriptor_layout = device
            .create_descriptor_set_layout(&descriptor_layout_info, None)
            .map_err(|error| format!("descriptor layout: {error}"))?;

        let push_range = vk::PushConstantRange {
            stage_flags: vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
            offset: 0,
            size: std::mem::size_of::<PushConstants>() as u32,
        };
        let set_layouts = [descriptor_layout];
        let pipeline_layout_info = vk::PipelineLayoutCreateInfo {
            set_layout_count: 1,
            p_set_layouts: set_layouts.as_ptr(),
            push_constant_range_count: 1,
            p_push_constant_ranges: &push_range,
            ..Default::default()
        };
        let pipeline_layout = device
            .create_pipeline_layout(&pipeline_layout_info, None)
            .map_err(|error| format!("pipeline layout: {error}"))?;

        let vertex = shader_module(device, VERTEX_SPV)?;
        let fragment = shader_module(device, FRAGMENT_SPV)?;
        let stages = [
            vk::PipelineShaderStageCreateInfo {
                stage: vk::ShaderStageFlags::VERTEX,
                module: vertex,
                p_name: c"main".as_ptr(),
                ..Default::default()
            },
            vk::PipelineShaderStageCreateInfo {
                stage: vk::ShaderStageFlags::FRAGMENT,
                module: fragment,
                p_name: c"main".as_ptr(),
                ..Default::default()
            },
        ];
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
        let input_assembly = vk::PipelineInputAssemblyStateCreateInfo {
            topology: vk::PrimitiveTopology::TRIANGLE_LIST,
            ..Default::default()
        };
        let viewport = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: extent.width as f32,
            height: extent.height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let scissor = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent,
        };
        let viewport_state = vk::PipelineViewportStateCreateInfo {
            viewport_count: 1,
            p_viewports: &viewport,
            scissor_count: 1,
            p_scissors: &scissor,
            ..Default::default()
        };
        let raster = vk::PipelineRasterizationStateCreateInfo {
            polygon_mode: vk::PolygonMode::FILL,
            cull_mode: vk::CullModeFlags::NONE,
            front_face: vk::FrontFace::COUNTER_CLOCKWISE,
            line_width: 1.0,
            ..Default::default()
        };
        let multisample = vk::PipelineMultisampleStateCreateInfo {
            rasterization_samples: vk::SampleCountFlags::TYPE_1,
            ..Default::default()
        };
        let blend_attachment = vk::PipelineColorBlendAttachmentState {
            blend_enable: vk::TRUE,
            src_color_blend_factor: vk::BlendFactor::SRC_ALPHA,
            dst_color_blend_factor: vk::BlendFactor::ONE_MINUS_SRC_ALPHA,
            color_blend_op: vk::BlendOp::ADD,
            src_alpha_blend_factor: vk::BlendFactor::ONE,
            dst_alpha_blend_factor: vk::BlendFactor::ONE_MINUS_SRC_ALPHA,
            alpha_blend_op: vk::BlendOp::ADD,
            color_write_mask: vk::ColorComponentFlags::RGBA,
        };
        let blend = vk::PipelineColorBlendStateCreateInfo {
            attachment_count: 1,
            p_attachments: &blend_attachment,
            ..Default::default()
        };
        let pipeline_info = vk::GraphicsPipelineCreateInfo {
            stage_count: stages.len() as u32,
            p_stages: stages.as_ptr(),
            p_vertex_input_state: &vertex_input,
            p_input_assembly_state: &input_assembly,
            p_viewport_state: &viewport_state,
            p_rasterization_state: &raster,
            p_multisample_state: &multisample,
            p_color_blend_state: &blend,
            layout: pipeline_layout,
            render_pass,
            subpass: 0,
            ..Default::default()
        };
        let pipeline = device
            .create_graphics_pipelines(vk::PipelineCache::null(), &[pipeline_info], None)
            .map_err(|(_, error)| format!("pipeline: {error}"))?
            .into_iter()
            .next()
            .ok_or("pipeline vacío")?;
        device.destroy_shader_module(vertex, None);
        device.destroy_shader_module(fragment, None);

        let sampler_info = vk::SamplerCreateInfo {
            mag_filter: vk::Filter::LINEAR,
            min_filter: vk::Filter::LINEAR,
            mipmap_mode: vk::SamplerMipmapMode::NEAREST,
            address_mode_u: vk::SamplerAddressMode::CLAMP_TO_EDGE,
            address_mode_v: vk::SamplerAddressMode::CLAMP_TO_EDGE,
            address_mode_w: vk::SamplerAddressMode::CLAMP_TO_EDGE,
            max_lod: 0.0,
            ..Default::default()
        };
        let sampler = device
            .create_sampler(&sampler_info, None)
            .map_err(|error| format!("sampler: {error}"))?;

        let pool_size = vk::DescriptorPoolSize {
            ty: vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            descriptor_count: 4,
        };
        let pool_info = vk::DescriptorPoolCreateInfo {
            max_sets: 2,
            pool_size_count: 1,
            p_pool_sizes: &pool_size,
            ..Default::default()
        };
        let descriptor_pool = device
            .create_descriptor_pool(&pool_info, None)
            .map_err(|error| format!("descriptor pool: {error}"))?;
        let layouts = [descriptor_layout, descriptor_layout];
        let set_info = vk::DescriptorSetAllocateInfo {
            descriptor_pool,
            descriptor_set_count: 2,
            p_set_layouts: layouts.as_ptr(),
            ..Default::default()
        };
        let sets = device
            .allocate_descriptor_sets(&set_info)
            .map_err(|error| format!("descriptor set: {error}"))?;
        let descriptor_sets = [
            *sets.first().ok_or("descriptor set vacío")?,
            *sets.get(1).ok_or("descriptor set vacío")?,
        ];

        let pool = vk::CommandPoolCreateInfo {
            queue_family_index: queue_family,
            ..Default::default()
        };
        let command_pool = device
            .create_command_pool(&pool, None)
            .map_err(|error| format!("command pool: {error}"))?;
        let fence = device
            .create_fence(&vk::FenceCreateInfo::default(), None)
            .map_err(|error| format!("fence: {error}"))?;

        let mut image_views = Vec::with_capacity(images.len());
        for image in images {
            let view_info = vk::ImageViewCreateInfo {
                image: *image,
                view_type: vk::ImageViewType::TYPE_2D,
                format,
                subresource_range: vk::ImageSubresourceRange {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    base_mip_level: 0,
                    level_count: 1,
                    base_array_layer: 0,
                    layer_count: 1,
                },
                ..Default::default()
            };
            image_views.push(
                device
                    .create_image_view(&view_info, None)
                    .map_err(|error| format!("image view: {error}"))?,
            );
        }
        let mut framebuffers = Vec::with_capacity(image_views.len());
        for view in &image_views {
            let info = vk::FramebufferCreateInfo {
                render_pass,
                attachment_count: 1,
                p_attachments: view,
                width: extent.width,
                height: extent.height,
                layers: 1,
                ..Default::default()
            };
            framebuffers.push(
                device
                    .create_framebuffer(&info, None)
                    .map_err(|error| format!("framebuffer: {error}"))?,
            );
        }

        Ok(Self {
            render_pass,
            pipeline_layout,
            pipeline,
            descriptor_layout,
            descriptor_pool,
            descriptor_sets,
            sampler,
            swapchain_images: images.to_vec(),
            image_views,
            framebuffers,
            command_pool,
            queue_family,
            fence,
            extent,
            can_capture,
            textures: [None, None],
            texture_ids: [0, 0],
            backdrops: [None, None],
            texture_format: if is_srgb(format) {
                vk::Format::R8G8B8A8_SRGB
            } else {
                vk::Format::R8G8B8A8_UNORM
            },
            memory_properties,
        })
    }

    pub fn queue_family(&self) -> u32 {
        self.queue_family
    }

    pub unsafe fn draw(
        &mut self,
        device: &ash::Device,
        queue: vk::Queue,
        image_index: u32,
        panels: &[Toast],
        wait_semaphores: &[vk::Semaphore],
    ) -> Result<(), String> {
        let framebuffer = *self
            .framebuffers
            .get(image_index as usize)
            .ok_or("framebuffer fuera de rango")?;
        if self.extent.width == 0 || self.extent.height == 0 {
            return Ok(());
        }
        let positioned = layout_panels(
            panels,
            self.extent.width as f32,
            self.extent.height as f32,
        );
        if positioned.is_empty() {
            return Ok(());
        }
        let mut pending: Vec<(PendingTexture, u32, u32)> = Vec::new();
        let mut old_textures: Vec<Texture> = Vec::new();
        for panel in &positioned {
            let toast = &panel.toast;
            if toast.width == 0 || toast.height == 0 || toast.data.is_empty() {
                continue;
            }
            let slot = toast.slot.min(1);
            if self.texture_ids[slot] != toast.id || self.textures[slot].is_none() {
                let (texture, upload) = create_texture(
                    device,
                    &self.memory_properties,
                    self.texture_format,
                    toast,
                )?;
                if let Some(old) = self.textures[slot].take() {
                    old_textures.push(old);
                }
                self.textures[slot] = Some(texture);
                self.texture_ids[slot] = toast.id;
                pending.push((upload, toast.width, toast.height));
            }
        }

        for panel in &positioned {
            let toast = &panel.toast;
            if toast.width == 0
                || toast.height == 0
                || toast.data.is_empty()
                || !toast.blur
                || !self.can_capture
            {
                continue;
            }
            if toast.radius <= 0.0 {
                continue;
            }
            let slot = toast.slot.min(1);
            let margin = toast.radius.ceil() as u32;
            let width = toast.width + margin * 2;
            let height = toast.height + margin * 2;
            let matches = self.backdrops[slot]
                .as_ref()
                .map(|backdrop| backdrop.width == width && backdrop.height == height)
                .unwrap_or(false);
            if !matches {
                let backdrop = create_backdrop(
                    device,
                    &self.memory_properties,
                    self.texture_format,
                    width,
                    height,
                )?;
                if let Some(old) = self.backdrops[slot].take() {
                    destroy_backdrop(device, old);
                }
                self.backdrops[slot] = Some(backdrop);
            }
        }

        for panel in &positioned {
            let toast = &panel.toast;
            if toast.width == 0 || toast.height == 0 || toast.data.is_empty() {
                continue;
            }
            let slot = toast.slot.min(1);
            let Some(texture) = self.textures[slot].as_ref() else {
                continue;
            };
            let backdrop_view = if toast.blur && toast.radius > 0.0 && self.can_capture {
                self.backdrops[slot]
                    .as_ref()
                    .map(|backdrop| backdrop.view)
                    .unwrap_or(texture.view)
            } else {
                texture.view
            };
            let infos = [
                vk::DescriptorImageInfo {
                    sampler: self.sampler,
                    image_view: texture.view,
                    image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                },
                vk::DescriptorImageInfo {
                    sampler: self.sampler,
                    image_view: backdrop_view,
                    image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                },
            ];
            let writes = [
                vk::WriteDescriptorSet {
                    dst_set: self.descriptor_sets[slot],
                    dst_binding: 0,
                    descriptor_count: 1,
                    descriptor_type: vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
                    p_image_info: &infos[0],
                    ..Default::default()
                },
                vk::WriteDescriptorSet {
                    dst_set: self.descriptor_sets[slot],
                    dst_binding: 1,
                    descriptor_count: 1,
                    descriptor_type: vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
                    p_image_info: &infos[1],
                    ..Default::default()
                },
            ];
            device.update_descriptor_sets(&writes, &[]);
        }

        let command = device
            .allocate_command_buffers(&vk::CommandBufferAllocateInfo {
                command_pool: self.command_pool,
                level: vk::CommandBufferLevel::PRIMARY,
                command_buffer_count: 1,
                ..Default::default()
            })
            .map_err(|error| format!("allocate command: {error}"))?
            .into_iter()
            .next()
            .ok_or("command buffer vacío")?;
        let begin = vk::CommandBufferBeginInfo {
            flags: vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT,
            ..Default::default()
        };
        device
            .begin_command_buffer(command, &begin)
            .map_err(|error| format!("begin command: {error}"))?;

        let blur_panels: Vec<(&Toast, usize, u32, f32, f32)> = positioned
            .iter()
            .filter_map(|panel| {
                let toast = &panel.toast;
                if toast.width == 0 || toast.height == 0 || toast.data.is_empty() {
                    return None;
                }
                if !toast.blur || toast.radius <= 0.0 || !self.can_capture {
                    return None;
                }
                let slot = toast.slot.min(1);
                self.backdrops[slot]
                    .as_ref()
                    .map(|_| (toast, slot, toast.radius.ceil() as u32, panel.x, panel.y))
            })
            .collect();
        let mut blurred_slots = Vec::new();
        if !blur_panels.is_empty() {
            let color_range = vk::ImageSubresourceRange {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            };
            let to_transfer = vk::ImageMemoryBarrier {
                src_access_mask: vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
                dst_access_mask: vk::AccessFlags::TRANSFER_READ,
                old_layout: vk::ImageLayout::PRESENT_SRC_KHR,
                new_layout: vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                src_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                dst_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                image: self.swapchain_images[image_index as usize],
                subresource_range: color_range,
                ..Default::default()
            };
            device.cmd_pipeline_barrier(
                command,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_transfer],
            );
            for (toast, slot, margin, panel_x, panel_y) in &blur_panels {
                let Some(backdrop) = self.backdrops[*slot].as_ref() else {
                    continue;
                };
                let barrier = vk::ImageMemoryBarrier {
                    src_access_mask: if backdrop.ready {
                        vk::AccessFlags::SHADER_READ
                    } else {
                        vk::AccessFlags::empty()
                    },
                    dst_access_mask: vk::AccessFlags::TRANSFER_WRITE,
                    old_layout: if backdrop.ready {
                        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL
                    } else {
                        vk::ImageLayout::UNDEFINED
                    },
                    new_layout: vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    src_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                    dst_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                    image: backdrop.image,
                    subresource_range: color_range,
                    ..Default::default()
                };
                device.cmd_pipeline_barrier(
                    command,
                    if backdrop.ready {
                        vk::PipelineStageFlags::FRAGMENT_SHADER
                    } else {
                        vk::PipelineStageFlags::TOP_OF_PIPE
                    },
                    vk::PipelineStageFlags::TRANSFER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[barrier],
                );
                let x = (toast.width + margin * 2) as i32;
                let y = (toast.height + margin * 2) as i32;
                let src_x = panel_x.round() as i32 - *margin as i32;
                let src_y = panel_y.round() as i32 - *margin as i32;
                let blit = vk::ImageBlit {
                    src_subresource: vk::ImageSubresourceLayers {
                        aspect_mask: vk::ImageAspectFlags::COLOR,
                        mip_level: 0,
                        base_array_layer: 0,
                        layer_count: 1,
                    },
                    src_offsets: [
                        vk::Offset3D {
                            x: src_x,
                            y: src_y,
                            z: 0,
                        },
                        vk::Offset3D {
                            x: src_x + x,
                            y: src_y + y,
                            z: 1,
                        },
                    ],
                    dst_subresource: vk::ImageSubresourceLayers {
                        aspect_mask: vk::ImageAspectFlags::COLOR,
                        mip_level: 0,
                        base_array_layer: 0,
                        layer_count: 1,
                    },
                    dst_offsets: [
                        vk::Offset3D { x: 0, y: 0, z: 0 },
                        vk::Offset3D { x, y, z: 1 },
                    ],
                };
                device.cmd_blit_image(
                    command,
                    self.swapchain_images[image_index as usize],
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    backdrop.image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &[blit],
                    vk::Filter::NEAREST,
                );
                let to_shader = vk::ImageMemoryBarrier {
                    src_access_mask: vk::AccessFlags::TRANSFER_WRITE,
                    dst_access_mask: vk::AccessFlags::SHADER_READ,
                    old_layout: vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    new_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    src_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                    dst_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                    image: backdrop.image,
                    subresource_range: color_range,
                    ..Default::default()
                };
                device.cmd_pipeline_barrier(
                    command,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::FRAGMENT_SHADER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[to_shader],
                );
                blurred_slots.push(*slot);
            }
            let back_to_present = vk::ImageMemoryBarrier {
                src_access_mask: vk::AccessFlags::TRANSFER_READ,
                dst_access_mask: vk::AccessFlags::COLOR_ATTACHMENT_WRITE
                    | vk::AccessFlags::COLOR_ATTACHMENT_READ,
                old_layout: vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                new_layout: vk::ImageLayout::PRESENT_SRC_KHR,
                src_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                dst_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                image: self.swapchain_images[image_index as usize],
                subresource_range: color_range,
                ..Default::default()
            };
            device.cmd_pipeline_barrier(
                command,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[back_to_present],
            );
        }

        for (upload, width, height) in &pending {
            let range = vk::ImageSubresourceRange {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            };
            let to_transfer = vk::ImageMemoryBarrier {
                src_access_mask: vk::AccessFlags::empty(),
                dst_access_mask: vk::AccessFlags::TRANSFER_WRITE,
                old_layout: vk::ImageLayout::UNDEFINED,
                new_layout: vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                src_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                dst_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                image: upload.image,
                subresource_range: range,
                ..Default::default()
            };
            device.cmd_pipeline_barrier(
                command,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_transfer],
            );
            let copy = vk::BufferImageCopy {
                image_subresource: vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                },
                image_extent: vk::Extent3D {
                    width: *width,
                    height: *height,
                    depth: 1,
                },
                ..Default::default()
            };
            device.cmd_copy_buffer_to_image(
                command,
                upload.staging,
                upload.image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[copy],
            );
            let to_shader = vk::ImageMemoryBarrier {
                src_access_mask: vk::AccessFlags::TRANSFER_WRITE,
                dst_access_mask: vk::AccessFlags::SHADER_READ,
                old_layout: vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                new_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                src_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                dst_queue_family_index: vk::QUEUE_FAMILY_IGNORED,
                image: upload.image,
                subresource_range: range,
                ..Default::default()
            };
            device.cmd_pipeline_barrier(
                command,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_shader],
            );
        }

        let render_area = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: self.extent,
        };
        let render_info = vk::RenderPassBeginInfo {
            render_pass: self.render_pass,
            framebuffer,
            render_area,
            clear_value_count: 0,
            ..Default::default()
        };
        device.cmd_begin_render_pass(command, &render_info, vk::SubpassContents::INLINE);
        device.cmd_bind_pipeline(command, vk::PipelineBindPoint::GRAPHICS, self.pipeline);
        for panel in &positioned {
            let toast = &panel.toast;
            if toast.width == 0 || toast.height == 0 || toast.data.is_empty() {
                continue;
            }
            let slot = toast.slot.min(1);
            device.cmd_bind_descriptor_sets(
                command,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipeline_layout,
                0,
                &[self.descriptor_sets[slot]],
                &[],
            );
            let (backdrop_size, blur) = if toast.blur {
                let margin = toast.radius.ceil();
                self.backdrops[slot]
                    .as_ref()
                    .filter(|_| self.can_capture)
                    .map(|backdrop| {
                        (
                            [backdrop.width as f32, backdrop.height as f32],
                            [toast.radius, margin, 1.0, 1.0],
                        )
                    })
                    .unwrap_or(([1.0, 1.0], [toast.radius, margin, 1.0, 0.0]))
            } else {
                ([1.0, 1.0], [0.0, 0.0, 0.0, 0.0])
            };
            let push = PushConstants {
                origin: [panel.x, panel.y],
                size: [toast.width as f32, toast.height as f32],
                viewport: [self.extent.width as f32, self.extent.height as f32],
                backdrop_size,
                blur,
                opacity: panel.opacity,
                _padding: [0.0; 3],
            };
            device.cmd_push_constants(
                command,
                self.pipeline_layout,
                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                0,
                std::slice::from_raw_parts(
                    &push as *const PushConstants as *const u8,
                    std::mem::size_of::<PushConstants>(),
                ),
            );
            device.cmd_draw(command, 6, 1, 0, 0);
        }
        device.cmd_end_render_pass(command);
        device
            .end_command_buffer(command)
            .map_err(|error| format!("end command: {error}"))?;

        device
            .reset_fences(&[self.fence])
            .map_err(|error| format!("reset fence: {error}"))?;
        if wait_semaphores.is_empty() {
            device
                .queue_wait_idle(queue)
                .map_err(|error| format!("queue wait: {error}"))?;
        }
        let wait_stages = vec![
            vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT | vk::PipelineStageFlags::TRANSFER;
            wait_semaphores.len()
        ];
        let submit = vk::SubmitInfo {
            wait_semaphore_count: wait_semaphores.len() as u32,
            p_wait_semaphores: wait_semaphores.as_ptr(),
            p_wait_dst_stage_mask: wait_stages.as_ptr(),
            command_buffer_count: 1,
            p_command_buffers: &command,
            signal_semaphore_count: wait_semaphores.len() as u32,
            p_signal_semaphores: wait_semaphores.as_ptr(),
            ..Default::default()
        };
        device
            .queue_submit(queue, &[submit], self.fence)
            .map_err(|error| format!("queue submit: {error}"))?;
        device
            .wait_for_fences(&[self.fence], true, u64::MAX)
            .map_err(|error| format!("wait fence: {error}"))?;
        device.free_command_buffers(self.command_pool, &[command]);

        for (upload, _, _) in pending {
            device.destroy_buffer(upload.staging, None);
            device.free_memory(upload.staging_memory, None);
        }
        for texture in old_textures {
            destroy_texture(device, texture);
        }
        for slot in blurred_slots {
            if let Some(backdrop) = self.backdrops[slot].as_mut() {
                backdrop.ready = true;
            }
        }
        Ok(())
    }

    pub unsafe fn destroy(&mut self, device: &ash::Device) {
        for slot in &mut self.textures {
            if let Some(texture) = slot.take() {
                destroy_texture(device, texture);
            }
        }
        for slot in &mut self.backdrops {
            if let Some(backdrop) = slot.take() {
                destroy_backdrop(device, backdrop);
            }
        }
        device.destroy_fence(self.fence, None);
        device.destroy_command_pool(self.command_pool, None);
        for framebuffer in self.framebuffers.drain(..) {
            device.destroy_framebuffer(framebuffer, None);
        }
        for view in self.image_views.drain(..) {
            device.destroy_image_view(view, None);
        }
        device.destroy_sampler(self.sampler, None);
        device.destroy_descriptor_pool(self.descriptor_pool, None);
        device.destroy_descriptor_set_layout(self.descriptor_layout, None);
        device.destroy_pipeline(self.pipeline, None);
        device.destroy_pipeline_layout(self.pipeline_layout, None);
        device.destroy_render_pass(self.render_pass, None);
    }
}

fn shader_module(device: &ash::Device, bytes: &[u8]) -> Result<vk::ShaderModule, String> {
    let (chunks, _) = bytes.as_chunks::<4>();
    let words: Vec<u32> = chunks
        .iter()
        .map(|chunk| u32::from_le_bytes(*chunk))
        .collect();
    let info = vk::ShaderModuleCreateInfo {
        code_size: bytes.len(),
        p_code: words.as_ptr(),
        ..Default::default()
    };
    unsafe { device.create_shader_module(&info, None) }
        .map_err(|error| format!("shader module: {error}"))
}

fn is_srgb(format: vk::Format) -> bool {
    matches!(
        format,
        vk::Format::R8G8B8A8_SRGB
            | vk::Format::B8G8R8A8_SRGB
            | vk::Format::A8B8G8R8_SRGB_PACK32
    )
}

unsafe fn create_texture(
    device: &ash::Device,
    memory_properties: &vk::PhysicalDeviceMemoryProperties,
    format: vk::Format,
    toast: &Toast,
) -> Result<(Texture, PendingTexture), String> {
    let size = toast.data.len() as u64;
    let staging_info = vk::BufferCreateInfo {
        size,
        usage: vk::BufferUsageFlags::TRANSFER_SRC,
        sharing_mode: vk::SharingMode::EXCLUSIVE,
        ..Default::default()
    };
    let staging = device
        .create_buffer(&staging_info, None)
        .map_err(|error| format!("staging buffer: {error}"))?;
    let requirements = device.get_buffer_memory_requirements(staging);
    let staging_memory = device
        .allocate_memory(
            &vk::MemoryAllocateInfo {
                allocation_size: requirements.size,
                memory_type_index: find_memory_type(
                    memory_properties,
                    requirements.memory_type_bits,
                    vk::MemoryPropertyFlags::HOST_VISIBLE
                        | vk::MemoryPropertyFlags::HOST_COHERENT,
                )?,
                ..Default::default()
            },
            None,
        )
        .map_err(|error| format!("staging memory: {error}"))?;
    device
        .bind_buffer_memory(staging, staging_memory, 0)
        .map_err(|error| format!("bind staging: {error}"))?;
    let mapped = device
        .map_memory(staging_memory, 0, size, vk::MemoryMapFlags::empty())
        .map_err(|error| format!("map staging: {error}"))?;
    std::ptr::copy_nonoverlapping(toast.data.as_ptr(), mapped as *mut u8, toast.data.len());
    device.unmap_memory(staging_memory);

    let image_info = vk::ImageCreateInfo {
        image_type: vk::ImageType::TYPE_2D,
        format,
        extent: vk::Extent3D {
            width: toast.width,
            height: toast.height,
            depth: 1,
        },
        mip_levels: 1,
        array_layers: 1,
        samples: vk::SampleCountFlags::TYPE_1,
        tiling: vk::ImageTiling::OPTIMAL,
        usage: vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED,
        sharing_mode: vk::SharingMode::EXCLUSIVE,
        initial_layout: vk::ImageLayout::UNDEFINED,
        ..Default::default()
    };
    let image = device
        .create_image(&image_info, None)
        .map_err(|error| format!("texture image: {error}"))?;
    let requirements = device.get_image_memory_requirements(image);
    let memory = device
        .allocate_memory(
            &vk::MemoryAllocateInfo {
                allocation_size: requirements.size,
                memory_type_index: find_memory_type(
                    memory_properties,
                    requirements.memory_type_bits,
                    vk::MemoryPropertyFlags::DEVICE_LOCAL,
                )?,
                ..Default::default()
            },
            None,
        )
        .map_err(|error| format!("texture memory: {error}"))?;
    device
        .bind_image_memory(image, memory, 0)
        .map_err(|error| format!("bind texture: {error}"))?;
    let view_info = vk::ImageViewCreateInfo {
        image,
        view_type: vk::ImageViewType::TYPE_2D,
        format,
        subresource_range: vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        },
        ..Default::default()
    };
    let view = device
        .create_image_view(&view_info, None)
        .map_err(|error| format!("texture view: {error}"))?;
    Ok((
        Texture { image, memory, view },
        PendingTexture {
            image,
            staging,
            staging_memory,
        },
    ))
}

fn find_memory_type(
    properties: &vk::PhysicalDeviceMemoryProperties,
    bits: u32,
    required: vk::MemoryPropertyFlags,
) -> Result<u32, String> {
    for index in 0..properties.memory_type_count {
        if bits & (1 << index) != 0 {
            let flags = properties.memory_types[index as usize].property_flags;
            if flags.contains(required) {
                return Ok(index);
            }
        }
    }
    Err("memoria Vulkan compatible no encontrada".into())
}

unsafe fn destroy_texture(device: &ash::Device, texture: Texture) {
    device.destroy_image_view(texture.view, None);
    device.destroy_image(texture.image, None);
    device.free_memory(texture.memory, None);
}

unsafe fn create_backdrop(
    device: &ash::Device,
    memory_properties: &vk::PhysicalDeviceMemoryProperties,
    format: vk::Format,
    width: u32,
    height: u32,
) -> Result<Backdrop, String> {
    let image_info = vk::ImageCreateInfo {
        image_type: vk::ImageType::TYPE_2D,
        format,
        extent: vk::Extent3D {
            width,
            height,
            depth: 1,
        },
        mip_levels: 1,
        array_layers: 1,
        samples: vk::SampleCountFlags::TYPE_1,
        tiling: vk::ImageTiling::OPTIMAL,
        usage: vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED,
        sharing_mode: vk::SharingMode::EXCLUSIVE,
        initial_layout: vk::ImageLayout::UNDEFINED,
        ..Default::default()
    };
    let image = device
        .create_image(&image_info, None)
        .map_err(|error| format!("backdrop image: {error}"))?;
    let requirements = device.get_image_memory_requirements(image);
    let memory = device
        .allocate_memory(
            &vk::MemoryAllocateInfo {
                allocation_size: requirements.size,
                memory_type_index: find_memory_type(
                    memory_properties,
                    requirements.memory_type_bits,
                    vk::MemoryPropertyFlags::DEVICE_LOCAL,
                )?,
                ..Default::default()
            },
            None,
        )
        .map_err(|error| format!("backdrop memory: {error}"))?;
    device
        .bind_image_memory(image, memory, 0)
        .map_err(|error| format!("bind backdrop: {error}"))?;
    let view_info = vk::ImageViewCreateInfo {
        image,
        view_type: vk::ImageViewType::TYPE_2D,
        format,
        subresource_range: vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        },
        ..Default::default()
    };
    let view = device
        .create_image_view(&view_info, None)
        .map_err(|error| format!("backdrop view: {error}"))?;
    Ok(Backdrop {
        image,
        memory,
        view,
        width,
        height,
        ready: false,
    })
}

unsafe fn destroy_backdrop(device: &ash::Device, backdrop: Backdrop) {
    device.destroy_image_view(backdrop.view, None);
    device.destroy_image(backdrop.image, None);
    device.free_memory(backdrop.memory, None);
}
