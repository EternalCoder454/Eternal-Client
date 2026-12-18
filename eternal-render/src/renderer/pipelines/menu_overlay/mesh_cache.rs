//! Eternal: the last frames' menu meshes, reused while their elements and
//! everything building reads stay the same. The HUD is rebuilt as elements
//! every frame but rarely changes, and turning it into vertices was 2% of a
//! lobby frame; hashing the elements costs a small part of that.

use std::hash::{BuildHasher, Hash, Hasher};
use std::sync::Arc;

#[allow(unused_imports)]
use super::*;

/// Meshes kept: a frame builds up to three (before the blur, then below and
/// above the picture-in-picture), and one more spares a menu that alternates.
const CACHED_MESHES: usize = 4;

/// What [`MenuGeometry::build_mesh`] produced, with what it read that the
/// cache key leaves out.
pub(super) struct BuiltMesh {
    pub(super) vertices: Vec<Vertex>,
    pub(super) ops: Vec<DrawOp>,
    /// Each item icon's atlas key and the UVs it found, in the order looked
    /// up. A re-baked icon moves its UVs without any element changing.
    pub(super) item_lookups: Vec<(String, Option<[f32; 4]>)>,
    /// The inline objects the text drew, which the app loads into the atlas
    /// for the next frame.
    pub(super) drawn_objects: std::collections::HashMap<String, InlineObject>,
}

struct CachedMesh {
    key: u64,
    mesh: MenuMesh,
    item_lookups: Vec<(String, Option<[f32; 4]>)>,
    inline_objects: Vec<(String, InlineObject)>,
    last_used: u64,
}

#[derive(Default)]
pub(super) struct MeshCache {
    entries: Vec<CachedMesh>,
    /// Lookups so far, to tell the least recently used entry.
    uses: u64,
    /// The last [`MenuMesh::id`] handed out; ids are never reused, so a frame
    /// slot holding an old one can't mistake it for a new mesh.
    last_id: u64,
    /// Vertex buffers of dropped meshes, emptied, so building fills one
    /// that is already big enough instead of regrowing a new one (0.6% of
    /// a lobby frame went to those reallocations).
    spare: Vec<Vec<Vertex>>,
    /// The longest mesh built lately, in vertices, to reserve when no spare
    /// buffer is free; it decays so one huge screen doesn't stick.
    recent_len: usize,
}

impl MeshCache {
    /// Drops every mesh: an atlas or font a mesh read was replaced.
    pub(super) fn clear(&mut self) {
        for entry in std::mem::take(&mut self.entries) {
            self.recycle(entry.mesh);
        }
    }

    /// An empty vertex buffer for building `elements` elements.
    pub(super) fn vertex_buffer(&mut self, elements: usize) -> Vec<Vertex> {
        if elements == 0 {
            return Vec::new();
        }
        let mut vertices = self.spare.pop().unwrap_or_default();
        vertices.reserve(self.recent_len.max(elements * 24));
        vertices
    }

    /// Notes a mesh of `len` vertices was built.
    pub(super) fn built(&mut self, len: usize) {
        self.recent_len = len.max(self.recent_len - self.recent_len / 16);
    }

    /// Keeps `mesh`'s vertex buffer for a later build, once nothing else
    /// shares it.
    pub(super) fn recycle(&mut self, mesh: MenuMesh) {
        if let Ok(mut vertices) = Arc::try_unwrap(mesh.vertices)
            && vertices.capacity() > 0
            && self.spare.len() < CACHED_MESHES
        {
            vertices.clear();
            self.spare.push(vertices);
        }
    }

    /// The mesh built under `key`, if the item UVs it read are unchanged.
    /// Its inline objects count as drawn again, as building would record.
    pub(super) fn reuse(
        &mut self,
        key: u64,
        item_atlas_uvs: &HashMap<String, [f32; 4]>,
        drawn: &mut std::collections::HashMap<String, InlineObject>,
    ) -> Option<MenuMesh> {
        self.uses += 1;
        let entry = self.entries.iter_mut().find(|entry| entry.key == key)?;
        if entry
            .item_lookups
            .iter()
            .any(|(atlas_key, uv)| item_atlas_uvs.get(atlas_key) != uv.as_ref())
        {
            return None;
        }
        entry.last_used = self.uses;
        for (object_key, object) in &entry.inline_objects {
            if !drawn.contains_key(object_key) {
                drawn.insert(object_key.clone(), object.clone());
            }
        }
        Some(entry.mesh.share())
    }

    /// Keeps `built` under `key`, in place of a stale mesh with the same key
    /// or else the least recently used one, and returns it.
    pub(super) fn store(&mut self, key: u64, built: BuiltMesh) -> MenuMesh {
        self.last_id += 1;
        let entry = CachedMesh {
            key,
            mesh: MenuMesh {
                vertices: Arc::new(built.vertices),
                ops: Arc::new(built.ops),
                id: self.last_id,
            },
            item_lookups: built.item_lookups,
            inline_objects: built.drawn_objects.into_iter().collect(),
            last_used: self.uses,
        };
        let mesh = entry.mesh.share();
        let replaced = if let Some(slot) = self.entries.iter_mut().find(|e| e.key == key) {
            Some(std::mem::replace(slot, entry))
        } else if self.entries.len() < CACHED_MESHES {
            self.entries.push(entry);
            None
        } else {
            self.entries
                .iter_mut()
                .min_by_key(|e| e.last_used)
                .map(|oldest| std::mem::replace(oldest, entry))
        };
        if let Some(old) = replaced {
            self.recycle(old.mesh);
        }
        mesh
    }
}

/// The cache key of `elements` built against the glyph map `glyph_map`
/// ([`GlyphMap::id`]), or `None` when they hold something building doesn't
/// do the same way twice: tooltips follow the wheel's scroll
/// (`tooltip_scroll`), which no element carries.
pub(super) fn mesh_key(elements: &[MenuElement], glyph_map: Option<u64>) -> Option<u64> {
    let mut hasher = foldhash::fast::FixedState::default().build_hasher();
    glyph_map.hash(&mut hasher);
    elements.len().hash(&mut hasher);
    for element in elements {
        if !hash_element(&mut hasher, element) {
            return None;
        }
    }
    Some(hasher.finish())
}

fn floats(h: &mut impl Hasher, values: &[f32]) {
    for value in values {
        h.write_u32(value.to_bits());
    }
}

fn spans(h: &mut impl Hasher, spans: &[TextSpan]) {
    h.write_usize(spans.len());
    for span in spans {
        span.text.hash(h);
        floats(h, &span.color);
        h.write_u8(
            u8::from(span.bold)
                | u8::from(span.italic) << 1
                | u8::from(span.strikethrough) << 2
                | u8::from(span.underline) << 3
                | u8::from(span.obfuscated) << 4
                | u8::from(span.shadow_color.is_some()) << 5,
        );
        if let Some(shadow) = &span.shadow_color {
            floats(h, shadow);
        }
        span.font.hash(h);
        span.inline_object.hash(h);
    }
}

/// Hashes every field of `element` that building reads; false for one
/// [`mesh_key`] won't cache. Exhaustive, so a new element must say what of
/// it the mesh depends on.
fn hash_element(h: &mut impl Hasher, element: &MenuElement) -> bool {
    std::mem::discriminant(element).hash(h);
    match element {
        MenuElement::ScissorPush { x, y, w, h: height } => floats(h, &[*x, *y, *w, *height]),
        MenuElement::ScissorPop
        | MenuElement::BlurBackdrop
        | MenuElement::BlurBackground
        | MenuElement::PictureInPicture
        | MenuElement::EndPortalBackground => {}
        MenuElement::Rect {
            x,
            y,
            w,
            h: height,
            corner_radius,
            color,
        } => {
            floats(h, &[*x, *y, *w, *height, *corner_radius]);
            floats(h, color);
        }
        MenuElement::Text {
            x,
            y,
            text,
            scale,
            color,
            centered,
        } => {
            floats(h, &[*x, *y, *scale]);
            floats(h, color);
            text.hash(h);
            centered.hash(h);
        }
        MenuElement::TextSpans {
            x,
            y,
            spans: text,
            scale,
            centered,
        } => {
            floats(h, &[*x, *y, *scale]);
            spans(h, text);
            centered.hash(h);
        }
        MenuElement::TextFlat {
            x,
            y,
            text,
            scale,
            color,
        } => {
            floats(h, &[*x, *y, *scale]);
            floats(h, color);
            text.hash(h);
        }
        MenuElement::Icon {
            x,
            y,
            icon,
            scale,
            color,
        } => {
            floats(h, &[*x, *y, *scale]);
            floats(h, color);
            icon.hash(h);
        }
        MenuElement::Image {
            x,
            y,
            w,
            h: height,
            sprite,
            tint,
        }
        | MenuElement::ImageInvert {
            x,
            y,
            w,
            h: height,
            sprite,
            tint,
        } => {
            floats(h, &[*x, *y, *w, *height]);
            floats(h, tint);
            sprite.hash(h);
        }
        MenuElement::SubImage {
            x,
            y,
            w,
            h: height,
            sprite,
            src_rect,
            tint,
        } => {
            floats(h, &[*x, *y, *w, *height]);
            floats(h, src_rect);
            floats(h, tint);
            sprite.hash(h);
        }
        MenuElement::NineSlice {
            x,
            y,
            w,
            h: height,
            sprite,
            border,
            tint,
        } => {
            floats(h, &[*x, *y, *w, *height, *border]);
            floats(h, tint);
            sprite.hash(h);
        }
        MenuElement::TiledImage {
            x,
            y,
            w,
            h: height,
            sprite,
            tile_size,
            tint,
        } => {
            floats(h, &[*x, *y, *w, *height, *tile_size]);
            floats(h, tint);
            sprite.hash(h);
        }
        // The stack and its owner picked the icon's model and tints before
        // building, which reads only those.
        MenuElement::ItemIcon {
            x,
            y,
            w,
            h: height,
            item_name,
            item_tints,
            tint,
            ..
        } => {
            floats(h, &[*x, *y, *w, *height]);
            floats(h, tint);
            item_name.hash(h);
            item_tints.hash(h);
        }
        // Swapped for its overlay before building, which draws nothing for
        // one left over.
        MenuElement::ItemCooldown { x, y, scale, .. } => floats(h, &[*x, *y, *scale]),
        MenuElement::McText {
            x,
            y,
            spans: text,
            scale,
            centered,
            shadow,
        } => {
            floats(h, &[*x, *y, *scale]);
            spans(h, text);
            centered.hash(h);
            shadow.hash(h);
        }
        MenuElement::McTextRotated {
            x,
            y,
            pivot,
            rotation,
            spans: text,
            scale,
            shadow,
        } => {
            floats(h, &[*x, *y, pivot.0, pivot.1, *rotation, *scale]);
            spans(h, text);
            shadow.hash(h);
        }
        MenuElement::GradientRect {
            x,
            y,
            w,
            h: height,
            corner_radius,
            color_top,
            color_bottom,
        } => {
            floats(h, &[*x, *y, *w, *height, *corner_radius]);
            floats(h, color_top);
            floats(h, color_bottom);
        }
        MenuElement::Tooltip { .. }
        | MenuElement::BundleTooltip { .. }
        | MenuElement::ShulkerTooltip { .. }
        | MenuElement::TooltipLines { .. } => return false,
        MenuElement::FrostedRect {
            x,
            y,
            w,
            h: height,
            corner_radius,
            tint,
        } => {
            floats(h, &[*x, *y, *w, *height, *corner_radius]);
            floats(h, tint);
        }
        MenuElement::Favicon {
            x,
            y,
            size,
            address,
        } => {
            floats(h, &[*x, *y, *size]);
            address.hash(h);
        }
        MenuElement::SkinFace {
            x,
            y,
            size,
            uuid,
            tint,
        } => {
            floats(h, &[*x, *y, *size]);
            floats(h, tint);
            uuid.hash(h);
        }
        MenuElement::Vignette {
            w,
            h: height,
            brightness,
            warning,
        } => floats(h, &[*w, *height, *brightness, *warning]),
        MenuElement::CreditsVignette { w, h: height }
        | MenuElement::PumpkinOverlay { w, h: height } => floats(h, &[*w, *height]),
        MenuElement::CameraTexture {
            which,
            x,
            y,
            w,
            h: height,
            alpha,
        } => {
            std::mem::discriminant(which).hash(h);
            floats(h, &[*x, *y, *w, *height, *alpha]);
        }
        MenuElement::UnderwaterOverlay {
            w,
            h: height,
            u0,
            v0,
            brightness,
        } => floats(h, &[*w, *height, *u0, *v0, *brightness]),
        MenuElement::SleepOverlay {
            w,
            h: height,
            amount,
        } => floats(h, &[*w, *height, *amount]),
    }
    true
}
