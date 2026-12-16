//! A biome colormap (`textures/colormap/*.png`): vanilla `GrassColor` and
//! `FoliageColor`'s lookup by temperature and downfall (Eternal: from the
//! client's chunk mesher, 2026-12-15 crate split).

use eternal_resources::ResourceId;

pub struct Colormap {
    pixels: Vec<[u8; 3]>,
}

impl Colormap {
    pub fn load(
        resources: &dyn eternal_resources::managers::ResourceManager,
        colormap_id: &ResourceId,
    ) -> Self {
        let resource = resources.get_resource(colormap_id).ok().flatten();
        Self::from_content(resource.as_ref().map(|resource| resource.content()))
    }

    pub fn from_content(content: Option<&eternal_resources::ResourceContent>) -> Self {
        let pixels = content
            .and_then(eternal_resources::png::load_cpu_resource_png)
            .map(|(data, _w, _h)| {
                data.chunks(4)
                    .take(256 * 256)
                    .map(|c| [c[0], c[1], c[2]])
                    .collect()
            })
            .unwrap_or_else(|| Self::fallback().pixels);
        Self { pixels }
    }

    /// A map filled with vanilla's default grass color, used when the PNG
    /// can't be loaded.
    pub fn fallback() -> Self {
        Self::from_pixels(vec![[145, 189, 89]; 256 * 256])
    }

    pub fn from_pixels(pixels: Vec<[u8; 3]>) -> Self {
        Self { pixels }
    }

    fn pixel(&self, temperature: f32, downfall: f32) -> [u8; 3] {
        let t = temperature.clamp(0.0, 1.0);
        let d = (downfall.clamp(0.0, 1.0)) * t;
        let x = ((1.0 - t) * 255.0) as usize;
        let y = ((1.0 - d) * 255.0) as usize;
        let idx = (y * 256 + x).min(256 * 256 - 1);
        self.pixels[idx]
    }

    pub fn lookup(&self, temperature: f32, downfall: f32) -> [f32; 3] {
        self.pixel(temperature, downfall)
            .map(|channel| channel as f32 / 255.0)
    }

    /// Vanilla `GrassColor.get` as packed `0xRRGGBB`.
    pub fn rgb(&self, temperature: f32, downfall: f32) -> u32 {
        let [r, g, b] = self.pixel(temperature, downfall);
        u32::from_be_bytes([0, r, g, b])
    }
}
