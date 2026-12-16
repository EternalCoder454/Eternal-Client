use std::collections::HashMap;

use crate::renderer::rhi;

// Target capacity per atlas page in slots. The atlas is sized to fit this many
// at the active slot size, clamped to MIN_ATLAS_PX so very small slots still
// hit the device's framebuffer minimums. MAX_ATLAS_PX is a conservative cap;
// vanilla queries `RenderSystem.getDevice().limits().maxTextureSizeForFormat`.
const TARGET_SLOT_CAPACITY: u32 = 256;
const MIN_ATLAS_PX: u32 = 512;
const MAX_ATLAS_PX: u32 = 4096;

// TODO: vanilla marks an item animated when any of its quads samples an
// animated sprite (`CuboidItemModelWrapper`, material flag 2) and re-renders
// it every frame, so a magma block icon animates; pomme bakes those once.
pub fn is_animated_item(item_name: &str) -> bool {
    matches!(item_name, "compass" | "recovery_compass" | "clock")
}

const COLOR_FORMAT: rhi::TextureFormat = rhi::TextureFormat::Rgba8Unorm;

/// Returns the slot size in pixels matching `16 * gui_scale` at the Auto GUI
/// scale, the vanilla formula (`GuiRenderer.prepareItemElements`). 16 is the
/// base item size in logical GUI units; multiplying by gui_scale makes the bake
/// 1:1 with display.
pub fn slot_px_for_screen(screen_w: f32, screen_h: f32, enforce_unicode: bool) -> u32 {
    (16.0 * crate::renderer::gui::gui_scale(screen_w, screen_h, 0, enforce_unicode)).round() as u32
}

/// Picks the smallest power-of-two atlas size that fits TARGET_SLOT_CAPACITY
/// slots of the given size, clamped to [MIN_ATLAS_PX, MAX_ATLAS_PX].
fn atlas_px_for_slot(slot_px: u32) -> u32 {
    let slots_per_side = (TARGET_SLOT_CAPACITY as f32).sqrt().ceil() as u32;
    let needed = slots_per_side * slot_px;
    needed.next_power_of_two().clamp(MIN_ATLAS_PX, MAX_ATLAS_PX)
}

#[derive(Clone, Copy)]
pub enum SlotState {
    Empty,
    Stale,
    Ready,
}

/// Eternal: the most cells per side an icon may take (see [`Slot::span`]).
pub const MAX_SPAN: u32 = 5;

/// Eternal: one cell's width in UV, so a drawn icon can tell how many cells
/// its UVs cover (f32 bits).
static CELL_UV: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Eternal: how many slots per side an icon with UVs `uv` covers: 1 for a
/// plain item; more for a model its GUI transform draws past its slot,
/// centered on the slot, as vanilla draws items unclipped.
pub fn icon_span_of_uv(uv: &[f32; 4]) -> u32 {
    let cell = f32::from_bits(CELL_UV.load(std::sync::atomic::Ordering::Relaxed));
    if cell <= 0.0 {
        return 1;
    }
    ((uv[2] - uv[0]).abs() / cell)
        .round()
        .clamp(1.0, MAX_SPAN as f32) as u32
}

#[derive(Clone, Copy)]
pub struct Slot {
    x: u32,
    y: u32,
    /// Eternal: cells per side, odd; the item's own slot is the middle one.
    span: u32,
}

struct SlotInternal {
    x: u32,
    y: u32,
    fresh: bool,
    discard_after_frame: bool,
    /// Eternal: on the block's top-left cell, the cells per side it holds.
    span: u32,
}

struct DynamicAtlasAllocator {
    slots: Vec<SlotInternal>,
    used_by_key: HashMap<String, usize>,
    free: Vec<bool>,
    width: u32,
}

impl DynamicAtlasAllocator {
    fn new(width: u32, height: u32) -> Self {
        let total = (width * height) as usize;
        let mut slots = Vec::with_capacity(total);
        for y in 0..height {
            for x in 0..width {
                slots.push(SlotInternal {
                    x,
                    y,
                    fresh: true,
                    discard_after_frame: false,
                    span: 1,
                });
            }
        }
        Self {
            slots,
            used_by_key: HashMap::new(),
            free: vec![true; total],
            width,
        }
    }

    /// Eternal: the cells of the `span`-wide block whose top-left is `idx`.
    fn block(&self, idx: usize, span: u32) -> impl Iterator<Item = usize> + use<> {
        let width = self.width as usize;
        let span = span as usize;
        (0..span).flat_map(move |dy| (0..span).map(move |dx| idx + dy * width + dx))
    }

    fn get_or_allocate(
        &mut self,
        key: &str,
        discard_after_frame: bool,
        span: u32,
    ) -> Option<(Slot, SlotState)> {
        if let Some(&idx) = self.used_by_key.get(key) {
            let s = &mut self.slots[idx];
            if s.span == span {
                s.discard_after_frame |= discard_after_frame;
                return Some((
                    Slot {
                        x: s.x,
                        y: s.y,
                        span,
                    },
                    SlotState::Ready,
                ));
            }
            // Eternal: the same key wants another size now.
            self.release(key);
        }
        let height = self.slots.len() as u32 / self.width.max(1);
        let idx = (0..self.slots.len()).find(|&idx| {
            let s = &self.slots[idx];
            s.x + span <= self.width
                && s.y + span <= height
                && self.block(idx, span).all(|cell| self.free[cell])
        })?;
        let fresh = self.block(idx, span).all(|cell| self.slots[cell].fresh);
        for cell in self.block(idx, span) {
            self.free[cell] = false;
            self.slots[cell].fresh = false;
        }
        let s = &mut self.slots[idx];
        let state = if fresh {
            SlotState::Empty
        } else {
            SlotState::Stale
        };
        s.discard_after_frame = discard_after_frame;
        s.span = span;
        let slot = Slot {
            x: s.x,
            y: s.y,
            span,
        };
        self.used_by_key.insert(key.to_string(), idx);
        Some((slot, state))
    }

    /// Eternal: frees `key`'s block, every cell of it.
    fn release(&mut self, key: &str) {
        if let Some(idx) = self.used_by_key.remove(key) {
            let span = self.slots[idx].span;
            for cell in self.block(idx, span) {
                self.free[cell] = true;
            }
            self.slots[idx].discard_after_frame = false;
        }
    }

    fn has_space_for_all<V>(&self, keys: &HashMap<String, V>) -> bool {
        let mut total = self.used_by_key.len();
        for key in keys.keys() {
            if !self.used_by_key.contains_key(key) {
                total += 1;
            }
        }
        total <= self.slots.len()
    }

    fn reclaim_space_for<V>(&mut self, keys: &HashMap<String, V>) -> bool {
        let preexisting = keys
            .keys()
            .filter(|k| self.used_by_key.contains_key(*k))
            .count();
        if preexisting == keys.len() {
            return true;
        }
        let mut needed = keys.len() - preexisting;
        self.free_slot_if(|key, _| {
            if needed == 0 || keys.contains_key(key) {
                false
            } else {
                needed -= 1;
                true
            }
        });
        needed == 0
    }

    fn end_frame(&mut self) {
        self.free_slot_if(|_, slot| slot.discard_after_frame);
    }

    /// Eternal: every slot holds some other layout's pixels, so a bake into
    /// it clears first.
    fn mark_all_stale(&mut self) {
        for slot in &mut self.slots {
            slot.fresh = false;
        }
    }

    fn invalidate_all(&mut self) {
        self.used_by_key.clear();
        self.free.fill(true);
        for slot in &mut self.slots {
            slot.discard_after_frame = false;
        }
    }

    fn free_slot_if(&mut self, mut predicate: impl FnMut(&str, &SlotInternal) -> bool) {
        let to_remove: Vec<String> = self
            .used_by_key
            .iter()
            .filter_map(|(k, &idx)| {
                if predicate(k, &self.slots[idx]) {
                    Some(k.clone())
                } else {
                    None
                }
            })
            .collect();
        for key in to_remove {
            self.release(&key);
        }
    }
}

pub struct GuiItemAtlas {
    color: rhi::backend::Texture,
    depth: rhi::backend::Texture,
    sampler: rhi::backend::Sampler,
    slot_px: u32,
    atlas_px: u32,
    allocator: DynamicAtlasAllocator,
}

impl GuiItemAtlas {
    pub fn new(device: &rhi::backend::Device, slot_px: u32) -> Self {
        Self::new_on(device, slot_px, None)
    }

    /// Eternal: with `encoder`, the first clear is recorded on it, in place
    /// of a submission of its own.
    pub fn new_on(
        device: &rhi::backend::Device,
        slot_px: u32,
        encoder: Option<&rhi::backend::CommandEncoder>,
    ) -> Self {
        let atlas_px = atlas_px_for_slot(slot_px);
        let slots_per_side = atlas_px / slot_px;
        set_cell_uv(slot_px, atlas_px); // Eternal

        let color = rhi::backend::Texture::new(
            device,
            &rhi::TextureDesc::new(
                "gui_item_atlas_color",
                atlas_px,
                atlas_px,
                COLOR_FORMAT,
                rhi::TextureUsages::RENDER_ATTACHMENT
                    | rhi::TextureUsages::TEXTURE_BINDING
                    | rhi::TextureUsages::COPY_DST,
            ),
        );
        let depth = rhi::backend::Texture::new(
            device,
            &rhi::TextureDesc::new(
                "gui_item_atlas_depth",
                atlas_px,
                atlas_px,
                rhi::TextureFormat::Depth32Float,
                rhi::TextureUsages::RENDER_ATTACHMENT,
            ),
        );

        match encoder {
            Some(encoder) => record_color_clear_and_transition(encoder, color.handle()),
            None => init_color_clear_and_transition(device, color.handle()),
        }

        let sampler = rhi::backend::create_sampler(device, &rhi::SamplerDesc::NEAREST);

        Self {
            color,
            depth,
            sampler,
            slot_px,
            atlas_px,
            allocator: DynamicAtlasAllocator::new(slots_per_side, slots_per_side),
        }
    }

    /// Eternal: moves to `slot_px` slots. When the atlas is the same size the
    /// texture stays and every slot goes stale (rebaked, after a clear);
    /// returns false. When it isn't, nothing changes and this returns true:
    /// the caller builds a new atlas.
    pub fn retarget(&mut self, slot_px: u32) -> bool {
        if atlas_px_for_slot(slot_px) != self.atlas_px {
            return true;
        }
        let per_side = self.atlas_px / slot_px;
        self.slot_px = slot_px;
        set_cell_uv(slot_px, self.atlas_px); // Eternal
        self.allocator = DynamicAtlasAllocator::new(per_side, per_side);
        self.allocator.mark_all_stale();
        false
    }

    pub fn slot_px(&self) -> u32 {
        self.slot_px
    }

    pub fn atlas_px(&self) -> u32 {
        self.atlas_px
    }

    pub fn targets(&self) -> rhi::backend::PipelineTargets {
        rhi::backend::PipelineTargets::new(rhi::backend::texture_format(COLOR_FORMAT), true)
    }

    /// Eternal: `span` cells per side (1 for a plain item).
    pub fn get_or_allocate(
        &mut self,
        item_name: &str,
        discard_after_frame: bool,
        span: u32,
    ) -> Option<(Slot, SlotState)> {
        self.allocator
            .get_or_allocate(item_name, discard_after_frame, span)
    }

    pub fn has_space_for_all<V>(&self, keys: &HashMap<String, V>) -> bool {
        self.allocator.has_space_for_all(keys)
    }

    pub fn reclaim_space_for<V>(&mut self, keys: &HashMap<String, V>) -> bool {
        self.allocator.reclaim_space_for(keys)
    }

    pub fn end_frame(&mut self) {
        self.allocator.end_frame();
    }

    pub fn invalidate_all(&mut self) {
        self.allocator.invalidate_all();
    }

    /// Top-origin pixel coordinates of the slot's upper-left corner; pair with
    /// `slot_px()` for the size.
    pub fn slot_origin_pixels(&self, slot: &Slot) -> (u32, u32) {
        // Eternal: the item's own slot, the middle of its block.
        let middle = slot.span / 2;
        (
            (slot.x + middle) * self.slot_px,
            (slot.y + middle) * self.slot_px,
        )
    }

    /// Bottom-origin framebuffer rect for the bake-pass scissor and slot clear.
    pub fn scissor_rect(&self, slot: &Slot) -> rhi::Rect {
        // Eternal: the whole block.
        rhi::Rect {
            x: slot.x * self.slot_px,
            y: self.atlas_px - (slot.y + slot.span) * self.slot_px,
            width: self.slot_px * slot.span,
            height: self.slot_px * slot.span,
        }
    }

    pub fn slot_uv(&self, slot: &Slot) -> [f32; 4] {
        // V decreases because the bake projection Y-flips the mesh into the
        // atlas image, so the slot's top-of-mesh lands at the higher V row.
        let step = self.slot_px as f32 / self.atlas_px as f32;
        let u0 = slot.x as f32 * step;
        let v0 = 1.0 - slot.y as f32 * step;
        let size = step * slot.span as f32; // Eternal: the whole block
        [u0, v0, u0 + size, v0 - size]
    }

    /// Draws into the atlas over a cleared depth buffer, keeping the slots
    /// already baked. [`Self::end_bake_pass`] hands it back to shaders.
    pub fn begin_bake_pass(
        &self,
        device: &rhi::backend::Device,
        encoder: &rhi::backend::CommandEncoder,
    ) -> rhi::backend::RenderPassEncoder {
        self.transition_color(
            encoder,
            rhi::TextureUse::ShaderRead,
            rhi::TextureUse::ColorAttachment,
        );
        let desc = rhi::backend::RenderPassDesc {
            color: Some(rhi::backend::ColorAttachment {
                texture: self.color.handle(),
                format: rhi::backend::texture_format(COLOR_FORMAT),
                load: rhi::LoadOp::Load,
                store: rhi::StoreOp::Store,
            }),
            extra_colors: Vec::new(),
            depth: Some(rhi::backend::DepthAttachment::cleared(self.depth.handle())),
            extent: rhi::Extent {
                width: self.atlas_px,
                height: self.atlas_px,
            },
        };
        encoder.begin_render_pass(device, &desc)
    }

    pub fn end_bake_pass(
        &self,
        encoder: &rhi::backend::CommandEncoder,
        pass: rhi::backend::RenderPassEncoder,
    ) {
        pass.end();
        self.transition_color(
            encoder,
            rhi::TextureUse::ColorAttachment,
            rhi::TextureUse::ShaderRead,
        );
    }

    fn transition_color(
        &self,
        encoder: &rhi::backend::CommandEncoder,
        from: rhi::TextureUse,
        to: rhi::TextureUse,
    ) {
        encoder.transition_textures(&[rhi::backend::TextureTransition::color(
            self.color.handle(),
            from,
            to,
        )]);
    }

    pub fn clear_slot_color(&self, pass: &rhi::backend::RenderPassEncoder, slot: &Slot) {
        pass.clear_color(self.scissor_rect(slot), [0.0; 4]);
    }

    pub fn color_texture(&self) -> rhi::backend::TextureHandle {
        self.color.handle()
    }

    pub fn sampler(&self) -> rhi::backend::Sampler {
        self.sampler
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        self.sampler.destroy(device);
        std::mem::take(&mut self.color).destroy(device);
        std::mem::take(&mut self.depth).destroy(device);
    }
}

fn set_cell_uv(slot_px: u32, atlas_px: u32) {
    let cell = slot_px as f32 / atlas_px as f32;
    CELL_UV.store(cell.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

fn init_color_clear_and_transition(
    device: &rhi::backend::Device,
    image: rhi::backend::TextureHandle,
) {
    device.submit(|encoder| record_color_clear_and_transition(encoder, image));
}

fn record_color_clear_and_transition(
    encoder: &rhi::backend::CommandEncoder,
    image: rhi::backend::TextureHandle,
) {
    encoder.transition_textures(&[rhi::backend::TextureTransition::color(
        image,
        rhi::TextureUse::Undefined,
        rhi::TextureUse::CopyDst,
    )]);
    encoder.clear_texture(image, rhi::TextureRange::BASE, [0.0; 4]);
    encoder.transition_textures(&[rhi::backend::TextureTransition::color(
        image,
        rhi::TextureUse::CopyDst,
        rhi::TextureUse::ShaderRead,
    )]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalidate_all_releases_cached_slots_as_stale() {
        let mut atlas = DynamicAtlasAllocator::new(2, 1);
        let (_, first_state) = atlas.get_or_allocate("cocoa_beans", false, 1).unwrap();
        assert!(matches!(first_state, SlotState::Empty));
        let (_, ready_state) = atlas.get_or_allocate("cocoa_beans", false, 1).unwrap();
        assert!(matches!(ready_state, SlotState::Ready));

        atlas.invalidate_all();

        let (_, rebake_state) = atlas.get_or_allocate("cocoa_beans", false, 1).unwrap();
        assert!(matches!(rebake_state, SlotState::Stale));
    }

    #[test]
    fn a_wide_icon_takes_a_block_and_frees_it_whole() {
        let mut atlas = DynamicAtlasAllocator::new(4, 4);
        let (wide, _) = atlas.get_or_allocate("button", false, 3).unwrap();
        assert_eq!((wide.x, wide.y, wide.span), (0, 0, 3));
        // Only the cells outside the 3x3 block are left: the next lands past
        // it.
        let (plain, _) = atlas.get_or_allocate("apple", false, 1).unwrap();
        assert_eq!((plain.x, plain.y), (3, 0));
        // No second 3x3 block fits.
        assert!(atlas.get_or_allocate("other_button", false, 3).is_none());
        atlas.free_slot_if(|key, _| key == "button");
        assert_eq!(atlas.free.iter().filter(|free| **free).count(), 15);
        let (again, state) = atlas.get_or_allocate("other_button", false, 3).unwrap();
        assert_eq!((again.x, again.y), (0, 0));
        assert!(matches!(state, SlotState::Stale));
    }
}
