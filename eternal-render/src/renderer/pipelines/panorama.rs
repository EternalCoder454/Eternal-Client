use eternal_resources::{ResourceContent, ResourceId, ResourceManager};

use crate::renderer::{rhi, shader, util};

// Minecraft panorama face order differs from Vulkan cubemap layer order
const FACE_TO_LAYER: [u32; 6] = [4, 1, 5, 0, 2, 3];

const PARAMS_LAYOUT: &[rhi::BindGroupLayoutEntry] = &[rhi::BindGroupLayoutEntry::uniform(
    rhi::ShaderStages::FRAGMENT,
)];
/// The six-face cube map, then its sampler.
const CUBE_LAYOUT: &[rhi::BindGroupLayoutEntry] = &[
    rhi::BindGroupLayoutEntry::texture(rhi::ShaderStages::FRAGMENT),
    rhi::BindGroupLayoutEntry::sampler(rhi::ShaderStages::FRAGMENT),
];

pub struct PanoramaPipeline {
    pipeline: rhi::backend::RenderPipeline,
    pipeline_layout: rhi::backend::PipelineLayout,
    params_layout: rhi::backend::BindGroupLayout,
    cube_layout: rhi::backend::BindGroupLayout,
    params_sets: Vec<rhi::backend::BindGroup>,
    cube_set: rhi::backend::BindGroup,
    params_buffers: Vec<rhi::backend::Buffer>,
    cube: rhi::backend::Texture,
    cube_sampler: rhi::backend::Sampler,
    has_cubemap: bool,
    /// Eternal: where the faces came from, to load them again after
    /// [`Self::park`].
    faces: Option<[ResourceContent; 6]>,
    parked: bool,
    /// Eternal: the faces decoding on a worker after [`Self::unpark`], so
    /// returning to the title screen doesn't stall on six PNG decodes.
    decoding: Option<std::thread::JoinHandle<Option<DecodedFaces>>>,
}

/// The six faces in cube-map layer order, flipped, and one face's size.
struct DecodedFaces {
    pixels: Vec<u8>,
    width: u32,
    height: u32,
}

impl PanoramaPipeline {
    /// `faces` comes from [`resolve_panorama_faces`]; `None` draws nothing.
    pub fn new(
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
        faces: Option<[ResourceContent; 6]>,
    ) -> Self {
        let params_layout = rhi::backend::create_bind_group_layout(device, PARAMS_LAYOUT);
        let cube_layout = rhi::backend::create_bind_group_layout(device, CUBE_LAYOUT);
        let pipeline_layout =
            rhi::backend::create_pipeline_layout(device, &[params_layout, cube_layout], None);

        let pipeline = create_pipeline(device, targets, pipeline_layout);

        let (params_sets, params_buffers) =
            util::create_uniform_sets(device, params_layout, 16, "panorama_params");

        let (cube, cube_sampler, has_cubemap) = load_cubemap(device, faces.as_ref());

        let cube_set = util::create_texture_group(device, cube_layout, cube.handle(), cube_sampler);
        let faces = faces.filter(|_| has_cubemap);

        Self {
            pipeline,
            pipeline_layout,
            params_layout,
            cube_layout,
            params_sets,
            cube_set,
            params_buffers,
            cube,
            cube_sampler,
            has_cubemap,
            faces,
            parked: false,
            decoding: None,
        }
    }

    /// Eternal: frees the cubemap while a world is drawn, which never shows
    /// it (33 MB of video memory for vanilla's panorama), keeping only where
    /// its faces come from. The frames in flight that drew it keep it until
    /// they finish, rather than the device being waited out.
    pub fn park(&mut self, device: &rhi::backend::Device, retired: &mut util::Retired) {
        if self.parked {
            // A decode the menus started and left is stale by their return.
            self.decoding = None;
            return;
        }
        if !self.has_cubemap {
            return;
        }
        let (cube, cube_sampler, _) = create_fallback_cubemap(device);
        self.install_retiring(device, cube, cube_sampler, false, retired);
        self.parked = true;
    }

    /// Eternal: loads a [`Self::park`]ed cubemap again for the menus. The
    /// faces decode on a worker; until they are in, the panorama isn't
    /// drawn. Call each menu frame, before it records.
    pub fn unpark(&mut self, device: &rhi::backend::Device, retired: &mut util::Retired) {
        if !self.parked {
            return;
        }
        if self.decoding.is_none() {
            let Some(faces) = self.faces.clone() else {
                // Nothing to decode: the fallback stays, as a missing panorama.
                self.parked = false;
                return;
            };
            self.decoding = std::thread::Builder::new()
                .name("panorama-decode".to_owned())
                .spawn(move || decode_faces(&faces))
                .map_err(|error| tracing::warn!("Panorama decode thread: {error}"))
                .ok();
            if self.decoding.is_none() {
                // No thread to be had: decode here, as before.
                let faces = self.faces.take();
                self.reload_cubemap(device, faces);
            }
            return;
        }
        let Some(decoding) = self.decoding.take_if(|decoding| decoding.is_finished()) else {
            return;
        };
        let decoded = decoding.join().unwrap_or_else(|_| {
            tracing::warn!("Panorama decode thread panicked");
            None
        });
        let (cube, cube_sampler, has_cubemap) = match decoded {
            Some(decoded) => upload_decoded(device, &decoded),
            None => create_fallback_cubemap(device),
        };
        self.install_retiring(device, cube, cube_sampler, has_cubemap, retired);
        if !has_cubemap {
            self.faces = None;
        }
        self.parked = false;
    }

    fn install(
        &mut self,
        device: &rhi::backend::Device,
        cube: rhi::backend::Texture,
        cube_sampler: rhi::backend::Sampler,
        has_cubemap: bool,
    ) {
        self.cube = cube;
        self.cube_sampler = cube_sampler;
        self.has_cubemap = has_cubemap;
        self.cube_set.replace(
            device,
            self.cube_layout,
            &util::texture_binding(self.cube.handle(), self.cube_sampler),
        );
    }

    /// Eternal: [`Self::install`] while frames in flight may still draw the
    /// old cube map; it, its sampler and its group are retired.
    fn install_retiring(
        &mut self,
        device: &rhi::backend::Device,
        cube: rhi::backend::Texture,
        cube_sampler: rhi::backend::Sampler,
        has_cubemap: bool,
        retired: &mut util::Retired,
    ) {
        let group =
            util::create_texture_group(device, self.cube_layout, cube.handle(), cube_sampler);
        let old_cube = std::mem::replace(&mut self.cube, cube);
        let old_group = std::mem::replace(&mut self.cube_set, group);
        let old_sampler = std::mem::replace(&mut self.cube_sampler, cube_sampler);
        self.has_cubemap = has_cubemap;
        retired.retire(old_cube, old_group);
        retired.defer(move |device| old_sampler.destroy(device));
    }

    pub fn draw(
        &mut self,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        scroll: f32,
        aspect: f32,
        blur: f32,
    ) {
        if !self.has_cubemap {
            return;
        }

        let data: [f32; 4] = [scroll, aspect, blur, 0.0];
        self.params_buffers[frame].write(bytemuck::cast_slice(&data));

        pass.set_pipeline(&self.pipeline);
        pass.set_bind_groups(0, &[self.params_sets[frame], self.cube_set]);
        pass.draw(3, 1, 0, 0);
    }

    pub fn reload_cubemap(
        &mut self,
        device: &rhi::backend::Device,
        faces: Option<[ResourceContent; 6]>,
    ) {
        device.wait_idle();
        self.destroy_cube(device);
        // Eternal: a decode in flight is for faces these replace.
        self.decoding = None;

        let (cube, cube_sampler, has_cubemap) = load_cubemap(device, faces.as_ref());
        self.install(device, cube, cube_sampler, has_cubemap);
        self.faces = faces.filter(|_| has_cubemap);
        self.parked = false;
    }

    /// Eternal: a pack's new faces. While [`Self::park`]ed, as in a world,
    /// they wait for [`Self::unpark`] instead of being decoded now (about
    /// 80 ms of a resource swap).
    pub fn replace_faces(
        &mut self,
        device: &rhi::backend::Device,
        faces: Option<[ResourceContent; 6]>,
    ) {
        if self.parked {
            self.faces = faces;
            // Eternal: a decode in flight is of the old faces.
            self.decoding = None;
        } else {
            self.reload_cubemap(device, faces);
        }
    }

    fn destroy_cube(&mut self, device: &rhi::backend::Device) {
        self.cube_sampler.destroy(device);
        std::mem::take(&mut self.cube).destroy(device);
    }

    pub fn recreate_pipeline(
        &mut self,
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
    ) {
        self.pipeline.destroy(device);
        self.pipeline = create_pipeline(device, targets, self.pipeline_layout);
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        util::destroy_buffers(device, &mut self.params_buffers);
        self.destroy_cube(device);

        self.pipeline.destroy(device);
        self.pipeline_layout.destroy(device);
        util::destroy_bind_groups(device, self.params_sets.drain(..));
        self.cube_set.destroy(device);
        self.params_layout.destroy(device);
        self.cube_layout.destroy(device);
    }
}

/// Resolve each face independently through normal resource priority.
/// Capture all six active winners before decoding; a corrupt selected face
/// must hide the cubemap, not retry a lower resource.
pub fn resolve_panorama_faces(resources: &dyn ResourceManager) -> Option<[ResourceContent; 6]> {
    (0..6)
        .map(|face| {
            eternal_resources::assets::resource_content(
                resources,
                &ResourceId::from_parts(
                    "minecraft",
                    &format!("textures/gui/title/background/panorama_{face}.png"),
                )
                .expect("valid panorama resource ID"),
            )
            .ok()
        })
        .collect::<Option<Vec<_>>>()?
        .try_into()
        .ok()
}

fn flip_horizontal(data: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut out = vec![0u8; data.len()];
    let stride = (w * 4) as usize;
    for y in 0..h as usize {
        for x in 0..w as usize {
            let src = y * stride + x * 4;
            let dst = y * stride + (w as usize - 1 - x) * 4;
            out[dst..dst + 4].copy_from_slice(&data[src..src + 4]);
        }
    }
    out
}

fn load_cubemap(
    device: &rhi::backend::Device,
    face_paths: Option<&[ResourceContent; 6]>,
) -> (rhi::backend::Texture, rhi::backend::Sampler, bool) {
    let Some(face_paths) = face_paths else {
        tracing::info!("Panorama faces not found, skipping cubemap");
        return create_fallback_cubemap(device);
    };
    match decode_faces(face_paths) {
        Some(decoded) => upload_decoded(device, &decoded),
        None => create_fallback_cubemap(device),
    }
}

/// The faces decoded and laid out for the upload, on any thread; `None` when
/// one is a placeholder or unreadable.
fn decode_faces(face_paths: &[ResourceContent; 6]) -> Option<DecodedFaces> {
    let mut faces: Vec<Vec<u8>> = Vec::new();
    let mut face_w = 0u32;
    let mut face_h = 0u32;

    for (i, path) in face_paths.iter().enumerate() {
        match util::load_resource_png(path) {
            Some((data, w, h)) if w > 1 && h > 1 => {
                face_w = w;
                face_h = h;
                faces.push(data);
            }
            _ => {
                tracing::info!("Panorama face {i} is a placeholder, skipping cubemap");
                return None;
            }
        }
    }

    let face_bytes = (face_w * face_h * 4) as usize;
    let mut staging_data = vec![0u8; face_bytes * 6];

    for (panorama_idx, face_data) in faces.iter().enumerate() {
        let layer = FACE_TO_LAYER[panorama_idx] as usize;
        let flipped = flip_horizontal(face_data, face_w, face_h);
        staging_data[layer * face_bytes..(layer + 1) * face_bytes].copy_from_slice(&flipped);
    }
    Some(DecodedFaces {
        pixels: staging_data,
        width: face_w,
        height: face_h,
    })
}

/// The cube map from [`decode_faces`]' output, its mips made on the GPU.
fn upload_decoded(
    device: &rhi::backend::Device,
    decoded: &DecodedFaces,
) -> (rhi::backend::Texture, rhi::backend::Sampler, bool) {
    let (face_w, face_h) = (decoded.width, decoded.height);
    let texture = create_cubemap(device, face_w, face_h);
    let staging_buffer = rhi::backend::Buffer::with_data(
        device,
        "panorama_cubemap_staging",
        &decoded.pixels,
        rhi::BufferUsages::COPY_SRC,
    );

    upload_cubemap(
        device,
        staging_buffer.handle(),
        texture.handle(),
        face_w,
        face_h,
    );
    staging_buffer.destroy(device);

    let mip_levels = mip_levels_for(face_w, face_h);
    let sampler =
        rhi::backend::create_sampler(device, &rhi::SamplerDesc::LINEAR.with_mips(mip_levels));

    tracing::info!("Panorama cubemap loaded: {face_w}x{face_h} per face, {mip_levels} mip levels");

    (texture, sampler, true)
}

fn mip_levels_for(w: u32, h: u32) -> u32 {
    (w.max(h) as f32).log2().floor() as u32 + 1
}

fn create_cubemap(device: &rhi::backend::Device, width: u32, height: u32) -> rhi::backend::Texture {
    rhi::backend::Texture::new(
        device,
        &rhi::TextureDesc {
            layers: 6,
            mip_levels: mip_levels_for(width, height),
            dimension: rhi::TextureViewDimension::Cube,
            ..rhi::TextureDesc::new(
                "panorama_cubemap",
                width,
                height,
                rhi::TextureFormat::Rgba8Unorm,
                rhi::TextureUsages::COPY_DST
                    | rhi::TextureUsages::COPY_SRC
                    | rhi::TextureUsages::TEXTURE_BINDING,
            )
        },
    )
}

fn upload_cubemap(
    device: &rhi::backend::Device,
    staging_buffer: rhi::backend::BufferHandle,
    texture: rhi::backend::TextureHandle,
    face_w: u32,
    face_h: u32,
) {
    use rhi::TextureUse;

    let mip_levels = mip_levels_for(face_w, face_h);
    let face_bytes = (face_w * face_h * 4) as u64;
    let copies = util::layer_copies(face_w, face_h, 6, face_bytes);
    let mips = |first_mip, mips| rhi::TextureRange {
        first_mip,
        mips,
        first_layer: 0,
        layers: 6,
    };
    let mip = |level, from, to| rhi::backend::TextureTransition {
        texture,
        range: mips(level, 1),
        from,
        to,
    };

    device.submit(|encoder| {
        encoder.transition_textures(&[rhi::backend::TextureTransition {
            texture,
            range: mips(0, mip_levels),
            from: TextureUse::Undefined,
            to: TextureUse::CopyDst,
        }]);
        encoder.copy_buffer_to_texture(staging_buffer, texture, &copies);

        let mut mip_w = face_w;
        let mut mip_h = face_h;
        for level in 1..mip_levels {
            encoder.transition_textures(&[mip(
                level - 1,
                TextureUse::CopyDst,
                TextureUse::CopySrc,
            )]);
            let next_w = (mip_w / 2).max(1);
            let next_h = (mip_h / 2).max(1);
            encoder.blit(
                texture,
                texture,
                &rhi::Blit {
                    src_level: level - 1,
                    src_size: [mip_w, mip_h],
                    dst_level: level,
                    dst_size: [next_w, next_h],
                    layers: 6,
                },
            );
            encoder.transition_textures(&[mip(
                level - 1,
                TextureUse::CopySrc,
                TextureUse::ShaderRead,
            )]);
            mip_w = next_w;
            mip_h = next_h;
        }
        encoder.transition_textures(&[mip(
            mip_levels - 1,
            TextureUse::CopyDst,
            TextureUse::ShaderRead,
        )]);
    });
}

fn create_fallback_cubemap(
    device: &rhi::backend::Device,
) -> (rhi::backend::Texture, rhi::backend::Sampler, bool) {
    let texture = create_cubemap(device, 1, 1);
    let sampler = rhi::backend::create_sampler(device, &rhi::SamplerDesc::LINEAR_REPEAT);

    (texture, sampler, false)
}

fn create_pipeline(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
) -> rhi::backend::RenderPipeline {
    rhi::backend::create_render_pipeline(
        device,
        targets,
        layout,
        &rhi::RenderPipelineDesc::new(
            "panorama",
            shader::include_shader!("panorama.vert"),
            shader::include_shader!("panorama.frag"),
            &[],
        ),
    )
}
