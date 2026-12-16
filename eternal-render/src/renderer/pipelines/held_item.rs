use eternal_game::world::block::item_model::DisplayContext;
use eternal_game::world::block::model::{CardinalLightType, ModelInputs};
use eternal_rhi as rhi;
use eternal_terrain::chunk::atlas::TextureAtlas;
use eternal_terrain::chunk::block_lighter::LightLevels;
use glam::{Mat3, Mat4, Vec3};

// Eternal: in `eternal_game::player::hand_anim` (2026-12-15 crate split).
pub use crate::player::hand_anim::{EatAnim, HandRenderSelection, UseAnim};
use crate::renderer::camera::CameraUniform;
use crate::renderer::pipelines::item_display::{DisplayKeys, DisplayResolver, DisplayTransform};
use crate::renderer::pipelines::item_entity::{
    self, ItemEntityPipeline, ItemMarks, ItemPipelineShared,
};
use crate::renderer::pipelines::lightmap::Lightmap;
use crate::renderer::pipelines::{core_item, hand};

pub struct HeldItemInfo {
    /// The item model whose `display` places it.
    pub display: Option<String>,
    /// The baked mesh this stack draws with
    /// (`BlockRenderAssets::resolve_item`).
    pub model: String,
    pub item_tints: Vec<u32>,
    pub has_3d_model: bool,
    pub charged_crossbow: bool,
    /// A `ShieldItem`, which raises without the block pose's turn.
    pub shield: bool,
    /// Eternal: `ItemStack.hasFoil`.
    pub glint: bool,
}

/// One first-person hand holding an item (vanilla `submitArmWithItem` for a
/// non-empty stack).
pub struct HeldHand<'a> {
    pub item: &'a HeldItemInfo,
    pub main_hand: bool,
    pub right_arm: bool,
    pub swing_progress: f32,
    pub use_anim: Option<UseAnim>,
    /// Eternal: vanilla `inverseArmHeight`, 0 raised to 1 lowered.
    pub inverse_arm_height: f32,
}

/// An item in a hand of the inventory's player preview (vanilla
/// `ItemInHandLayer.submitArmWithItem` drawn under `ENTITY_IN_UI` light).
pub struct PreviewHand<'a> {
    pub item: &'a HeldItemInfo,
    pub right_arm: bool,
    /// The hand's transform, up to the item's display transform.
    pub hand: Mat4,
}

/// One display context's keys for the right then the left hand: the left
/// hand tries its own key first, then the right's, and mirrors whichever it
/// finds (vanilla `ItemTransform.apply`'s left-hand fix).
type HandKeys = [DisplayKeys; 2];

const FIRST_PERSON_KEYS: HandKeys = [
    &["firstperson_righthand"],
    &["firstperson_lefthand", "firstperson_righthand"],
];
const THIRD_PERSON_KEYS: HandKeys = [
    &["thirdperson_righthand"],
    &["thirdperson_lefthand", "thirdperson_righthand"],
];

pub struct HeldItemPipeline {
    pipeline: rhi::backend::RenderPipeline,
    shared: ItemPipelineShared,
    /// The player preview's own camera and instances, as first person draws
    /// in the same frame.
    preview: ItemPipelineShared,
    display: DisplayResolver,
    /// Eternal: foil items' second draw.
    glint: super::item_glint::GlintPass,
    /// Eternal: a resource pack's core `item` program, which vanilla draws
    /// the hand's items with too ([`core_item`]).
    core: Option<core_item::CoreItem>,
    targets: rhi::backend::PipelineTargets,
}

impl HeldItemPipeline {
    pub fn new(
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
        atlas: &TextureAtlas,
        inputs: &ModelInputs,
        lightmap: &Lightmap,
    ) -> Self {
        let shared = ItemPipelineShared::new(device, atlas, lightmap, "held_item");
        let preview = ItemPipelineShared::new(device, atlas, lightmap, "preview_item");
        let pipeline = item_entity::create_pipeline(device, targets, shared.pipeline_layout);
        let glint = super::item_glint::GlintPass::new(
            device,
            targets,
            &shared,
            rhi::FrontFace::Ccw,
            true,
            atlas.size,
        );
        Self {
            pipeline,
            shared,
            preview,
            display: DisplayResolver::new(inputs),
            glint,
            core: None,
            targets,
        }
    }

    /// Eternal: loads a resource pack's core `item` program, or drops the
    /// last one. The GPU is idle.
    pub fn reload_core_shaders(
        &mut self,
        device: &rhi::backend::Device,
        resources: &dyn eternal_resources::ResourceManager,
    ) {
        if let Some(old) = self.core.take() {
            old.destroy(device);
        }
        self.core =
            core_item::CoreItem::load(device, self.targets, self.shared.tint_layout(), resources);
    }

    pub fn rebind_atlas(&mut self, device: &rhi::backend::Device, atlas: &TextureAtlas) {
        self.shared.rebind_atlas(device, atlas);
        self.preview.rebind_atlas(device, atlas);
        self.glint.atlas_px = atlas.size;
    }

    /// Eternal: the glint texture, or none to draw no glint.
    pub fn set_glint_texture(
        &mut self,
        device: &rhi::backend::Device,
        texture: Option<rhi::backend::TextureHandle>,
    ) {
        self.glint.set_texture(device, &self.shared, texture);
    }

    pub fn reload_display(&mut self, inputs: &ModelInputs) {
        self.display = DisplayResolver::new(inputs);
    }

    /// `item`'s display in one hand under `keys`, mirrored for the left.
    fn hand_display(
        &self,
        keys: HandKeys,
        item: &HeldItemInfo,
        default: DisplayTransform,
        right_arm: bool,
    ) -> DisplayTransform {
        if right_arm {
            self.display
                .resolve(item.display.as_deref(), keys[0], default)
        } else {
            self.display
                .resolve(item.display.as_deref(), keys[1], default)
                .mirrored()
        }
    }

    /// `item`'s display in `context`; `NONE` has none, and `ItemTransforms`
    /// leaves a missing one `NO_TRANSFORM`.
    pub fn context_display(
        &self,
        item: &HeldItemInfo,
        context: DisplayContext,
    ) -> DisplayTransform {
        use DisplayContext as C;
        let keys: DisplayKeys = match context {
            C::ThirdPersonLeftHand | C::ThirdPersonRightHand => {
                return self.third_person_display(item, context == C::ThirdPersonRightHand);
            }
            C::FirstPersonLeftHand | C::FirstPersonRightHand => {
                let right_arm = context == C::FirstPersonRightHand;
                let default = default_first_person(item.has_3d_model, right_arm);
                return self.hand_display(FIRST_PERSON_KEYS, item, default, right_arm);
            }
            C::None => return DisplayTransform::IDENTITY,
            C::Head => &["head"],
            C::Gui => &["gui"],
            C::Ground => &["ground"],
            C::Fixed => &["fixed"],
            C::OnShelf => &["on_shelf"],
        };
        self.display
            .resolve(item.display.as_deref(), keys, DisplayTransform::IDENTITY)
    }

    /// `item`'s `thirdperson_*hand` display, as an arm holds it.
    pub fn third_person_display(&self, item: &HeldItemInfo, right_arm: bool) -> DisplayTransform {
        let default = default_third_person(item.has_3d_model);
        self.hand_display(THIRD_PERSON_KEYS, item, default, right_arm)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_and_draw(
        &mut self,
        device: &rhi::backend::Device,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        aspect: f32,
        hud_fov: f32,
        hands: &[HeldHand<'_>],
        meshes: &ItemEntityPipeline,
        bob: Mat4,
        hand_pose: Mat4,
        light: LightLevels,
        cardinal_light: CardinalLightType,
    ) {
        let uniform = CameraUniform::with_view_proj(hand::projection(aspect, hud_fov) * bob)
            .with_cardinal_light(cardinal_light);
        self.shared.update_camera(frame, &uniform);
        // Eternal: vanilla draws the hand's items with the core `item`
        // program too, in the hand's own space: the eye at its origin, the
        // bob as `ModelViewMat`, the hand's projection.
        let core = match (&mut self.core, meshes.core_frame()) {
            (Some(core), Some(world)) => {
                core.set_frame(core_item::CoreItemFrame {
                    view: bob,
                    projection: hand::gl_projection(aspect, hud_fov),
                    eye: Vec3::ZERO,
                    ..world
                });
                core.begin_frame(device, frame, meshes.core_textures())
            }
            _ => false,
        };

        let tint_count = hands.iter().map(|hand| hand.item.item_tints.len()).sum();
        // Eternal: room for each hand's glint copy.
        self.shared
            .begin_frame(device, frame, hands.len() * 2, tint_count);
        self.shared.bind(pass, frame, self.pipeline);
        let mut glints = Vec::new();
        for hand in hands {
            let item = hand.item;
            // Eternal: a player head binds its owner's skin.
            let Some((buffer, vertex_count, skin)) = meshes.skinned_mesh_handle(&item.model) else {
                continue;
            };
            let default = default_first_person(item.has_3d_model, hand.right_arm);
            let display = self.hand_display(FIRST_PERSON_KEYS, item, default, hand.right_arm);
            let invert = hand::arm_invert(hand.right_arm);
            let mut arm = match hand.use_anim {
                Some(UseAnim::Eat(anim)) => eat_item_matrix(anim, invert),
                Some(UseAnim::Block) if item.shield => item_arm_matrix(invert),
                Some(UseAnim::Block) => item_arm_matrix(invert) * block_matrix(invert),
                Some(UseAnim::Bow { time_held }) => {
                    item_arm_matrix(invert) * bow_matrix(time_held, invert)
                }
                None => first_person_item_matrix(hand.swing_progress, invert),
            };
            // Eternal: `applyItemArmTransform`'s `inverseArmHeight * -0.6`, a
            // translation beside the arm transform's: that leads every pose
            // but eating's, which ends with it.
            let lowered =
                Mat4::from_translation(Vec3::new(0.0, hand.inverse_arm_height * -0.6, 0.0));
            arm = match hand.use_anim {
                Some(UseAnim::Eat(_)) => arm * lowered,
                _ => lowered * arm,
            };
            // Vanilla `submitArmWithItem`'s crossbow branch: a charged one
            // held still in the main hand turns toward the crosshair.
            if item.charged_crossbow && hand.main_hand && hand.swing_progress < 0.001 {
                arm *= Mat4::from_translation(Vec3::new(invert * -0.641864, 0.0, 0.0))
                    * Mat4::from_rotation_y((invert * 10.0).to_radians());
            }
            let model = arm * display.to_matrix();
            let instance = self.shared.push_item(
                frame,
                &model,
                Mat3::from_mat4(hand_pose),
                light.lane(),
                &item.item_tints,
                ItemMarks::default(),
            );
            let through_core = core
                && skin.is_none()
                && self.core.as_ref().is_some_and(|program| {
                    let translucent = meshes.is_translucent(&item.model);
                    program.bind(pass, frame, translucent, self.shared.tint_set(frame))
                });
            if through_core {
                self.shared.bind_core_inputs(pass, frame);
            } else if skin.is_some() {
                self.shared.bind_texture(pass, skin);
            }
            pass.set_vertex_buffer(0, buffer);
            pass.draw(vertex_count, 1, 0, instance);
            if through_core {
                self.shared.bind(pass, frame, self.pipeline);
            } else if skin.is_some() {
                self.shared.bind_texture(pass, None);
            }
            if item.glint && self.glint.ready() {
                let marks = self.glint.marks_for(&item.model);
                let instance = self.shared.push_item(
                    frame,
                    &model,
                    Mat3::from_mat4(hand_pose),
                    light.lane(),
                    &[],
                    marks,
                );
                glints.push((buffer, vertex_count, instance));
            }
        }
        if !glints.is_empty() {
            self.glint.bind(pass, &self.shared, frame);
            for (buffer, vertex_count, instance) in glints {
                pass.set_vertex_buffer(0, buffer);
                pass.draw(vertex_count, 1, 0, instance);
            }
            self.shared.bind_texture(pass, None);
        }
    }

    /// Draws the preview's held items: `view_proj` is the preview's, and
    /// `normal_basis` turns its space into the GUI view space vanilla lights.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_preview(
        &mut self,
        device: &rhi::backend::Device,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        view_proj: Mat4,
        normal_basis: Mat3,
        hands: &[PreviewHand<'_>],
        meshes: &ItemEntityPipeline,
    ) {
        let uniform = CameraUniform::with_view_proj(view_proj).with_entity_in_ui_light();
        self.preview.update_camera(frame, &uniform);
        let tint_count = hands.iter().map(|hand| hand.item.item_tints.len()).sum();
        self.preview
            .begin_frame(device, frame, hands.len(), tint_count);
        self.preview.bind(pass, frame, self.pipeline);
        for hand in hands {
            let item = hand.item;
            // Eternal: a player head binds its owner's skin.
            let Some((buffer, vertex_count, skin)) = meshes.skinned_mesh_handle(&item.model) else {
                continue;
            };
            let display = self.third_person_display(item, hand.right_arm);
            let instance = self.preview.push_item(
                frame,
                &(hand.hand * display.to_matrix()),
                normal_basis,
                LightLevels::FULL_BRIGHT.lane(),
                &item.item_tints,
                ItemMarks::default(),
            );
            if skin.is_some() {
                self.preview.bind_texture(pass, skin);
            }
            pass.set_vertex_buffer(0, buffer);
            pass.draw(vertex_count, 1, 0, instance);
            if skin.is_some() {
                self.preview.bind_texture(pass, None);
            }
        }
    }

    pub fn recreate_pipeline(
        &mut self,
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
    ) {
        self.pipeline.destroy(device);
        self.pipeline = item_entity::create_pipeline(device, targets, self.shared.pipeline_layout);
        self.glint.recreate_pipeline(device, targets, &self.shared);
        self.targets = targets;
        if let Some(core) = &mut self.core {
            core.recreate_pipelines(device, targets);
        }
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        if let Some(core) = self.core.take() {
            core.destroy(device);
        }
        self.glint.destroy(device);
        self.pipeline.destroy(device);
        self.shared.destroy(device);
        self.preview.destroy(device);
    }
}

/// Vanilla `ItemInHandRenderer.applyItemArmTransform` (inverseArmHeight 0):
/// `invert` is [`hand::arm_invert`].
fn item_arm_matrix(invert: f32) -> Mat4 {
    Mat4::from_translation(Vec3::new(invert * 0.56, -0.52, -0.72))
}

// Vanilla ItemInHandRenderer: applyItemArmTransform + swingArm.
fn first_person_item_matrix(swing_progress: f32, invert: f32) -> Mat4 {
    let a = swing_progress;
    let sq = a.sqrt();
    let pi = std::f32::consts::PI;

    item_arm_matrix(invert)
        * Mat4::from_translation(Vec3::new(
            invert * -0.4 * (sq * pi).sin(),
            0.2 * (sq * pi * 2.0).sin(),
            -0.2 * (a * pi).sin(),
        ))
        * Mat4::from_rotation_y((invert * (45.0 + (a * a * pi).sin() * -20.0)).to_radians())
        * Mat4::from_rotation_z((invert * (sq * pi).sin() * -20.0).to_radians())
        * Mat4::from_rotation_x(((sq * pi).sin() * -80.0).to_radians())
        * Mat4::from_rotation_y((invert * -45.0).to_radians())
}

// Vanilla ItemInHandRenderer: applyEatTransform then applyItemArmTransform
// (EAT/DRINK skip the usual pre-transform).
fn eat_item_matrix(anim: EatAnim, invert: f32) -> Mat4 {
    let scaled = anim.curr_usage_time / anim.duration;
    // The chew bob runs after the first 20% of the eat, oscillating every 4
    // ticks; the jiggle shoves the item into the mouth over the last bite.
    let bob = if scaled < 0.8 {
        ((anim.curr_usage_time / 4.0 * std::f32::consts::PI).cos() * 0.1).abs()
    } else {
        0.0
    };
    let jiggle = 1.0 - (scaled as f64).powf(27.0) as f32;

    Mat4::from_translation(Vec3::new(invert * jiggle * 0.6, bob + jiggle * -0.5, 0.0))
        * Mat4::from_rotation_y((invert * jiggle * 90.0).to_radians())
        * Mat4::from_rotation_x((jiggle * 10.0).to_radians())
        * Mat4::from_rotation_z((invert * jiggle * 30.0).to_radians())
        * item_arm_matrix(invert)
}

/// The fallback first-person display: `block/block.json`'s for the hand, or
/// `item/generated.json`'s right-hand one, which its left hand reuses.
fn default_first_person(has_3d_model: bool, right_arm: bool) -> DisplayTransform {
    if has_3d_model {
        DisplayTransform {
            rotation: Vec3::new(0.0, if right_arm { 45.0 } else { 225.0 }, 0.0),
            translation: Vec3::ZERO,
            scale: Vec3::splat(0.40),
        }
    } else {
        DisplayTransform {
            rotation: Vec3::new(0.0, -90.0, 25.0),
            translation: Vec3::new(1.13, 3.2, 1.13) / 16.0,
            scale: Vec3::splat(0.68),
        }
    }
}

/// Vanilla `case BOW`: the bow turned to draw, shaking past a tenth of full
/// power, then pulled in and stretched with its power.
fn bow_matrix(time_held: f32, invert: f32) -> Mat4 {
    let pull = time_held / 20.0;
    let power = ((pull * pull + pull * 2.0) / 3.0).min(1.0);
    let shake = if power > 0.1 {
        ((time_held - 0.1) * 1.3).sin() * (power - 0.1)
    } else {
        0.0
    };
    Mat4::from_translation(Vec3::new(invert * -0.2785682, 0.18344387, 0.15731531))
        * Mat4::from_rotation_x((-13.935f32).to_radians())
        * Mat4::from_rotation_y((invert * 35.3f32).to_radians())
        * Mat4::from_rotation_z((invert * -9.785f32).to_radians())
        * Mat4::from_translation(Vec3::new(0.0, shake * 0.004, power * 0.04))
        * Mat4::from_scale(Vec3::new(1.0, 1.0, 1.0 + power * 0.2))
        * Mat4::from_rotation_y((invert * -45.0f32).to_radians())
}

/// Vanilla `FirstPersonHandsAndItemsRenderer`'s `BLOCK` pose for an item
/// other than a shield.
fn block_matrix(invert: f32) -> Mat4 {
    Mat4::from_translation(Vec3::new(invert * -0.14142136, 0.08, 0.14142136))
        * Mat4::from_rotation_x((-102.25f32).to_radians())
        * Mat4::from_rotation_y((invert * 13.365f32).to_radians())
        * Mat4::from_rotation_z((invert * 78.05f32).to_radians())
}

/// The fallback third-person right-hand display: `block/block.json`'s or
/// `item/generated.json`'s.
/// Vanilla `ItemInHandLayer.submitArmWithItem` after `translateToHand`:
/// from an arm's frame to the item's, up to its display transform.
pub fn arm_to_item(right_arm: bool, baby: bool) -> Mat4 {
    // `useBabyOffset`.
    let offset = if baby {
        Vec3::new(0.0, 1.0, -4.5)
    } else {
        Vec3::new(1.0, 2.0, -10.0)
    };
    let side = if right_arm { 1.0 } else { -1.0 };
    Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2)
        * Mat4::from_rotation_y(std::f32::consts::PI)
        * Mat4::from_translation(offset * Vec3::new(side, 1.0, 1.0) / 16.0)
}

fn default_third_person(has_3d_model: bool) -> DisplayTransform {
    if has_3d_model {
        DisplayTransform {
            rotation: Vec3::new(75.0, 45.0, 0.0),
            translation: Vec3::new(0.0, 2.5, 0.0) / 16.0,
            scale: Vec3::splat(0.375),
        }
    } else {
        DisplayTransform {
            rotation: Vec3::ZERO,
            translation: Vec3::new(0.0, 3.0, 1.0) / 16.0,
            scale: Vec3::splat(0.55),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `m` reflected across the X axis, as the left hand mirrors the right.
    fn mirror(m: Mat4) -> Mat4 {
        let flip = Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0));
        flip * m * flip
    }

    #[test]
    fn the_left_arm_mirrors_the_right() {
        for swing in [0.0, 0.3, 0.7, 1.0] {
            assert!(
                first_person_item_matrix(swing, -1.0)
                    .abs_diff_eq(mirror(first_person_item_matrix(swing, 1.0)), 1e-5),
                "swing {swing}"
            );
        }
        let anim = EatAnim {
            curr_usage_time: 12.0,
            duration: 32.0,
        };
        assert!(eat_item_matrix(anim, -1.0).abs_diff_eq(mirror(eat_item_matrix(anim, 1.0)), 1e-5));
        let display = default_first_person(false, true);
        assert!(
            display
                .mirrored()
                .to_matrix()
                .abs_diff_eq(mirror(display.to_matrix()), 1e-5)
        );
    }
}
