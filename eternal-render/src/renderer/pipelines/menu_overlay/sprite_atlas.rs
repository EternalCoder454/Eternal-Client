//! Building the GUI sprite atlas from the resource packs.

#[allow(unused_imports)]
use super::*;

pub(super) fn build_sprite_atlas(
    resources: &dyn ResourceManager,
    pomme_logo: Option<&image::RgbaImage>,
) -> (SpriteAtlas, AtlasImage) {
    let sprites = [
        (
            SpriteId::Hotbar,
            resource_id!("minecraft:textures/gui/sprites/hud/hotbar.png"),
            0.0,
        ),
        (
            SpriteId::GameModeSwitcherBackground,
            resource_id!("minecraft:textures/gui/container/gamemode_switcher.png"),
            0.0,
        ),
        (
            SpriteId::GameModeSwitcherSlot,
            resource_id!("minecraft:textures/gui/sprites/gamemode_switcher/slot.png"),
            0.0,
        ),
        (
            SpriteId::GameModeSwitcherSelection,
            resource_id!("minecraft:textures/gui/sprites/gamemode_switcher/selection.png"),
            0.0,
        ),
        (
            SpriteId::HotbarSelection,
            resource_id!("minecraft:textures/gui/sprites/hud/hotbar_selection.png"),
            0.0,
        ),
        (
            SpriteId::HotbarOffhandLeft,
            resource_id!("minecraft:textures/gui/sprites/hud/hotbar_offhand_left.png"),
            0.0,
        ),
        (
            SpriteId::HotbarOffhandRight,
            resource_id!("minecraft:textures/gui/sprites/hud/hotbar_offhand_right.png"),
            0.0,
        ),
        (
            SpriteId::EffectBackground,
            resource_id!("minecraft:textures/gui/sprites/hud/effect_background.png"),
            0.0,
        ),
        (
            SpriteId::EffectBackgroundAmbient,
            resource_id!("minecraft:textures/gui/sprites/hud/effect_background_ambient.png"),
            0.0,
        ),
        (
            SpriteId::EffectInventoryBackground,
            resource_id!(
                "minecraft:textures/gui/sprites/container/inventory/effect_background.png"
            ),
            4.0,
        ),
        (
            SpriteId::EffectInventoryBackgroundAmbient,
            resource_id!(
                "minecraft:textures/gui/sprites/container/inventory/effect_background_ambient.png"
            ),
            4.0,
        ),
        (
            SpriteId::SpectatorClose,
            resource_id!("minecraft:textures/gui/sprites/spectator/close.png"),
            0.0,
        ),
        (
            SpriteId::SpectatorScrollLeft,
            resource_id!("minecraft:textures/gui/sprites/spectator/scroll_left.png"),
            0.0,
        ),
        (
            SpriteId::SpectatorScrollRight,
            resource_id!("minecraft:textures/gui/sprites/spectator/scroll_right.png"),
            0.0,
        ),
        (
            SpriteId::SpectatorTeleportToPlayer,
            resource_id!("minecraft:textures/gui/sprites/spectator/teleport_to_player.png"),
            0.0,
        ),
        (
            SpriteId::SpectatorTeleportToTeam,
            resource_id!("minecraft:textures/gui/sprites/spectator/teleport_to_team.png"),
            0.0,
        ),
        (
            SpriteId::HeartContainer,
            resource_id!("minecraft:textures/gui/sprites/hud/heart/container.png"),
            0.0,
        ),
        (
            SpriteId::HeartFull,
            resource_id!("minecraft:textures/gui/sprites/hud/heart/full.png"),
            0.0,
        ),
        (
            SpriteId::HeartHalf,
            resource_id!("minecraft:textures/gui/sprites/hud/heart/half.png"),
            0.0,
        ),
        (
            SpriteId::HeartAbsorbingFull,
            resource_id!("minecraft:textures/gui/sprites/hud/heart/absorbing_full.png"),
            0.0,
        ),
        (
            SpriteId::HeartAbsorbingHalf,
            resource_id!("minecraft:textures/gui/sprites/hud/heart/absorbing_half.png"),
            0.0,
        ),
        (
            SpriteId::HeartContainerHardcore,
            resource_id!("minecraft:textures/gui/sprites/hud/heart/container_hardcore.png"),
            0.0,
        ),
        (
            SpriteId::HeartHardcoreFull,
            resource_id!("minecraft:textures/gui/sprites/hud/heart/hardcore_full.png"),
            0.0,
        ),
        (
            SpriteId::HeartHardcoreHalf,
            resource_id!("minecraft:textures/gui/sprites/hud/heart/hardcore_half.png"),
            0.0,
        ),
        (
            SpriteId::HeartAbsorbingHardcoreFull,
            resource_id!("minecraft:textures/gui/sprites/hud/heart/absorbing_hardcore_full.png"),
            0.0,
        ),
        (
            SpriteId::HeartAbsorbingHardcoreHalf,
            resource_id!("minecraft:textures/gui/sprites/hud/heart/absorbing_hardcore_half.png"),
            0.0,
        ),
        (
            SpriteId::HeartVehicleContainer,
            resource_id!("minecraft:textures/gui/sprites/hud/heart/vehicle_container.png"),
            0.0,
        ),
        (
            SpriteId::HeartVehicleFull,
            resource_id!("minecraft:textures/gui/sprites/hud/heart/vehicle_full.png"),
            0.0,
        ),
        (
            SpriteId::HeartVehicleHalf,
            resource_id!("minecraft:textures/gui/sprites/hud/heart/vehicle_half.png"),
            0.0,
        ),
        (
            SpriteId::FoodEmpty,
            resource_id!("minecraft:textures/gui/sprites/hud/food_empty.png"),
            0.0,
        ),
        (
            SpriteId::FoodFull,
            resource_id!("minecraft:textures/gui/sprites/hud/food_full.png"),
            0.0,
        ),
        (
            SpriteId::FoodHalf,
            resource_id!("minecraft:textures/gui/sprites/hud/food_half.png"),
            0.0,
        ),
        (
            SpriteId::AirFull,
            resource_id!("minecraft:textures/gui/sprites/hud/air.png"),
            0.0,
        ),
        (
            SpriteId::AirBursting,
            resource_id!("minecraft:textures/gui/sprites/hud/air_bursting.png"),
            0.0,
        ),
        (
            SpriteId::AirEmpty,
            resource_id!("minecraft:textures/gui/sprites/hud/air_empty.png"),
            0.0,
        ),
        (
            SpriteId::ArmorEmpty,
            resource_id!("minecraft:textures/gui/sprites/hud/armor_empty.png"),
            0.0,
        ),
        (
            SpriteId::ArmorHalf,
            resource_id!("minecraft:textures/gui/sprites/hud/armor_half.png"),
            0.0,
        ),
        (
            SpriteId::ArmorFull,
            resource_id!("minecraft:textures/gui/sprites/hud/armor_full.png"),
            0.0,
        ),
        (
            SpriteId::ExperienceBarBackground,
            resource_id!("minecraft:textures/gui/sprites/hud/experience_bar_background.png"),
            0.0,
        ),
        (
            SpriteId::ExperienceBarProgress,
            resource_id!("minecraft:textures/gui/sprites/hud/experience_bar_progress.png"),
            0.0,
        ),
        (
            SpriteId::Crosshair,
            resource_id!("minecraft:textures/gui/sprites/hud/crosshair.png"),
            0.0,
        ),
        (
            SpriteId::CrosshairAttackIndicatorFull,
            resource_id!("minecraft:textures/gui/sprites/hud/crosshair_attack_indicator_full.png"),
            0.0,
        ),
        (
            SpriteId::CrosshairAttackIndicatorBackground,
            resource_id!(
                "minecraft:textures/gui/sprites/hud/crosshair_attack_indicator_background.png"
            ),
            0.0,
        ),
        (
            SpriteId::CrosshairAttackIndicatorProgress,
            resource_id!(
                "minecraft:textures/gui/sprites/hud/crosshair_attack_indicator_progress.png"
            ),
            0.0,
        ),
        (
            SpriteId::HotbarAttackIndicatorBackground,
            resource_id!(
                "minecraft:textures/gui/sprites/hud/hotbar_attack_indicator_background.png"
            ),
            0.0,
        ),
        (
            SpriteId::HotbarAttackIndicatorProgress,
            resource_id!("minecraft:textures/gui/sprites/hud/hotbar_attack_indicator_progress.png"),
            0.0,
        ),
        (
            SpriteId::JumpBarBackground,
            resource_id!("minecraft:textures/gui/sprites/hud/jump_bar_background.png"),
            0.0,
        ),
        (
            SpriteId::JumpBarProgress,
            resource_id!("minecraft:textures/gui/sprites/hud/jump_bar_progress.png"),
            0.0,
        ),
        (
            SpriteId::LocatorDotDefault0,
            resource_id!("minecraft:textures/gui/sprites/hud/locator_bar_dot/default_0.png"),
            0.0,
        ),
        (
            SpriteId::LocatorDotDefault1,
            resource_id!("minecraft:textures/gui/sprites/hud/locator_bar_dot/default_1.png"),
            0.0,
        ),
        (
            SpriteId::LocatorDotDefault2,
            resource_id!("minecraft:textures/gui/sprites/hud/locator_bar_dot/default_2.png"),
            0.0,
        ),
        (
            SpriteId::LocatorDotDefault3,
            resource_id!("minecraft:textures/gui/sprites/hud/locator_bar_dot/default_3.png"),
            0.0,
        ),
        (
            SpriteId::LocatorDotBowtie,
            resource_id!("minecraft:textures/gui/sprites/hud/locator_bar_dot/bowtie.png"),
            0.0,
        ),
        (
            SpriteId::EmptyHelmet,
            resource_id!("minecraft:textures/gui/sprites/container/slot/helmet.png"),
            0.0,
        ),
        (
            SpriteId::EmptyChestplate,
            resource_id!("minecraft:textures/gui/sprites/container/slot/chestplate.png"),
            0.0,
        ),
        (
            SpriteId::EmptyLeggings,
            resource_id!("minecraft:textures/gui/sprites/container/slot/leggings.png"),
            0.0,
        ),
        (
            SpriteId::EmptyBoots,
            resource_id!("minecraft:textures/gui/sprites/container/slot/boots.png"),
            0.0,
        ),
        (
            SpriteId::EmptyShield,
            resource_id!("minecraft:textures/gui/sprites/container/slot/shield.png"),
            0.0,
        ),
        (
            SpriteId::SlotHighlightBack,
            resource_id!("minecraft:textures/gui/sprites/container/slot_highlight_back.png"),
            0.0,
        ),
        (
            SpriteId::SlotHighlightFront,
            resource_id!("minecraft:textures/gui/sprites/container/slot_highlight_front.png"),
            0.0,
        ),
        (
            SpriteId::AnvilTextField,
            resource_id!("minecraft:textures/gui/sprites/container/anvil/text_field.png"),
            0.0,
        ),
        (
            SpriteId::AnvilTextFieldDisabled,
            resource_id!("minecraft:textures/gui/sprites/container/anvil/text_field_disabled.png"),
            0.0,
        ),
        (
            SpriteId::AnvilError,
            resource_id!("minecraft:textures/gui/sprites/container/anvil/error.png"),
            0.0,
        ),
        (
            SpriteId::SmithingError,
            resource_id!("minecraft:textures/gui/sprites/container/smithing/error.png"),
            0.0,
        ),
        (
            SpriteId::GrindstoneError,
            resource_id!("minecraft:textures/gui/sprites/container/grindstone/error.png"),
            0.0,
        ),
        (
            SpriteId::LoomError,
            resource_id!("minecraft:textures/gui/sprites/container/loom/error.png"),
            0.0,
        ),
        (
            SpriteId::LoomPattern,
            resource_id!("minecraft:textures/gui/sprites/container/loom/pattern.png"),
            0.0,
        ),
        (
            SpriteId::LoomPatternHighlighted,
            resource_id!("minecraft:textures/gui/sprites/container/loom/pattern_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::LoomPatternSelected,
            resource_id!("minecraft:textures/gui/sprites/container/loom/pattern_selected.png"),
            0.0,
        ),
        (
            SpriteId::LoomScroller,
            resource_id!("minecraft:textures/gui/sprites/container/loom/scroller.png"),
            0.0,
        ),
        (
            SpriteId::LoomScrollerDisabled,
            resource_id!("minecraft:textures/gui/sprites/container/loom/scroller_disabled.png"),
            0.0,
        ),
        (
            SpriteId::CartographyError,
            resource_id!("minecraft:textures/gui/sprites/container/cartography_table/error.png"),
            0.0,
        ),
        (
            SpriteId::CartographyScaledMap,
            resource_id!(
                "minecraft:textures/gui/sprites/container/cartography_table/scaled_map.png"
            ),
            0.0,
        ),
        (
            SpriteId::CartographyDuplicatedMap,
            resource_id!(
                "minecraft:textures/gui/sprites/container/cartography_table/duplicated_map.png"
            ),
            0.0,
        ),
        (
            SpriteId::CartographyMap,
            resource_id!("minecraft:textures/gui/sprites/container/cartography_table/map.png"),
            0.0,
        ),
        (
            SpriteId::CartographyLocked,
            resource_id!("minecraft:textures/gui/sprites/container/cartography_table/locked.png"),
            0.0,
        ),
        (
            SpriteId::BeaconButton,
            resource_id!("minecraft:textures/gui/sprites/container/beacon/button.png"),
            0.0,
        ),
        (
            SpriteId::BeaconButtonDisabled,
            resource_id!("minecraft:textures/gui/sprites/container/beacon/button_disabled.png"),
            0.0,
        ),
        (
            SpriteId::BeaconButtonHighlighted,
            resource_id!("minecraft:textures/gui/sprites/container/beacon/button_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::BeaconButtonSelected,
            resource_id!("minecraft:textures/gui/sprites/container/beacon/button_selected.png"),
            0.0,
        ),
        (
            SpriteId::BeaconConfirm,
            resource_id!("minecraft:textures/gui/sprites/container/beacon/confirm.png"),
            0.0,
        ),
        (
            SpriteId::BeaconCancel,
            resource_id!("minecraft:textures/gui/sprites/container/beacon/cancel.png"),
            0.0,
        ),
        (
            SpriteId::HorseChestSlots,
            resource_id!("minecraft:textures/gui/sprites/container/horse/chest_slots.png"),
            0.0,
        ),
        (
            SpriteId::EmptyBanner,
            resource_id!("minecraft:textures/gui/sprites/container/slot/banner.png"),
            0.0,
        ),
        (
            SpriteId::EmptyDye,
            resource_id!("minecraft:textures/gui/sprites/container/slot/dye.png"),
            0.0,
        ),
        (
            SpriteId::EmptyBannerPattern,
            resource_id!("minecraft:textures/gui/sprites/container/slot/banner_pattern.png"),
            0.0,
        ),
        (
            SpriteId::EmptySaddle,
            resource_id!("minecraft:textures/gui/sprites/container/slot/saddle.png"),
            0.0,
        ),
        (
            SpriteId::EmptyHorseArmor,
            resource_id!("minecraft:textures/gui/sprites/container/slot/horse_armor.png"),
            0.0,
        ),
        (
            SpriteId::EmptyLlamaArmor,
            resource_id!("minecraft:textures/gui/sprites/container/slot/llama_armor.png"),
            0.0,
        ),
        (
            SpriteId::EmptyNautilusArmorInventory,
            resource_id!(
                "minecraft:textures/gui/sprites/container/slot/nautilus_armor_inventory.png"
            ),
            0.0,
        ),
        (
            SpriteId::SlotFrame,
            resource_id!("minecraft:textures/gui/sprites/container/slot.png"),
            0.0,
        ),
        (
            SpriteId::StonecutterScroller,
            resource_id!("minecraft:textures/gui/sprites/container/stonecutter/scroller.png"),
            0.0,
        ),
        (
            SpriteId::StonecutterScrollerDisabled,
            resource_id!(
                "minecraft:textures/gui/sprites/container/stonecutter/scroller_disabled.png"
            ),
            0.0,
        ),
        (
            SpriteId::StonecutterRecipe,
            resource_id!("minecraft:textures/gui/sprites/container/stonecutter/recipe.png"),
            0.0,
        ),
        (
            SpriteId::StonecutterRecipeHighlighted,
            resource_id!(
                "minecraft:textures/gui/sprites/container/stonecutter/recipe_highlighted.png"
            ),
            0.0,
        ),
        (
            SpriteId::StonecutterRecipeSelected,
            resource_id!(
                "minecraft:textures/gui/sprites/container/stonecutter/recipe_selected.png"
            ),
            0.0,
        ),
        (
            SpriteId::VillagerOutOfStock,
            resource_id!("minecraft:textures/gui/sprites/container/villager/out_of_stock.png"),
            0.0,
        ),
        (
            SpriteId::VillagerXpBarBackground,
            resource_id!(
                "minecraft:textures/gui/sprites/container/villager/experience_bar_background.png"
            ),
            0.0,
        ),
        (
            SpriteId::VillagerXpBarCurrent,
            resource_id!(
                "minecraft:textures/gui/sprites/container/villager/experience_bar_current.png"
            ),
            0.0,
        ),
        (
            SpriteId::VillagerXpBarResult,
            resource_id!(
                "minecraft:textures/gui/sprites/container/villager/experience_bar_result.png"
            ),
            0.0,
        ),
        (
            SpriteId::BookPageForward,
            resource_id!("minecraft:textures/gui/sprites/widget/page_forward.png"),
            0.0,
        ),
        (
            SpriteId::BookPageForwardHighlighted,
            resource_id!("minecraft:textures/gui/sprites/widget/page_forward_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::BookPageBackward,
            resource_id!("minecraft:textures/gui/sprites/widget/page_backward.png"),
            0.0,
        ),
        (
            SpriteId::BookPageBackwardHighlighted,
            resource_id!("minecraft:textures/gui/sprites/widget/page_backward_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::VillagerScroller,
            resource_id!("minecraft:textures/gui/sprites/container/villager/scroller.png"),
            0.0,
        ),
        (
            SpriteId::VillagerScrollerDisabled,
            resource_id!("minecraft:textures/gui/sprites/container/villager/scroller_disabled.png"),
            0.0,
        ),
        (
            SpriteId::VillagerTradeArrow,
            resource_id!("minecraft:textures/gui/sprites/container/villager/trade_arrow.png"),
            0.0,
        ),
        (
            SpriteId::VillagerTradeArrowOutOfStock,
            resource_id!(
                "minecraft:textures/gui/sprites/container/villager/trade_arrow_out_of_stock.png"
            ),
            0.0,
        ),
        (
            SpriteId::VillagerDiscountStrikethrough,
            resource_id!(
                "minecraft:textures/gui/sprites/container/villager/discount_strikethrough.png"
            ),
            0.0,
        ),
        (
            SpriteId::EmptySmithingTemplateArmorTrim,
            resource_id!(
                "minecraft:textures/gui/sprites/container/slot/smithing_template_armor_trim.png"
            ),
            0.0,
        ),
        (
            SpriteId::EmptySmithingTemplateNetheriteUpgrade,
            resource_id!(
                "minecraft:textures/gui/sprites/container/slot/smithing_template_netherite_upgrade.png"
            ),
            0.0,
        ),
        (
            SpriteId::EmptySword,
            resource_id!("minecraft:textures/gui/sprites/container/slot/sword.png"),
            0.0,
        ),
        (
            SpriteId::EmptyPickaxe,
            resource_id!("minecraft:textures/gui/sprites/container/slot/pickaxe.png"),
            0.0,
        ),
        (
            SpriteId::EmptyAxe,
            resource_id!("minecraft:textures/gui/sprites/container/slot/axe.png"),
            0.0,
        ),
        (
            SpriteId::EmptyHoe,
            resource_id!("minecraft:textures/gui/sprites/container/slot/hoe.png"),
            0.0,
        ),
        (
            SpriteId::EmptyShovel,
            resource_id!("minecraft:textures/gui/sprites/container/slot/shovel.png"),
            0.0,
        ),
        (
            SpriteId::EmptySpear,
            resource_id!("minecraft:textures/gui/sprites/container/slot/spear.png"),
            0.0,
        ),
        (
            SpriteId::EmptyNautilusArmor,
            resource_id!("minecraft:textures/gui/sprites/container/slot/nautilus_armor.png"),
            0.0,
        ),
        (
            SpriteId::EmptyIngot,
            resource_id!("minecraft:textures/gui/sprites/container/slot/ingot.png"),
            0.0,
        ),
        (
            SpriteId::EmptyRedstoneDust,
            resource_id!("minecraft:textures/gui/sprites/container/slot/redstone_dust.png"),
            0.0,
        ),
        (
            SpriteId::EmptyQuartz,
            resource_id!("minecraft:textures/gui/sprites/container/slot/quartz.png"),
            0.0,
        ),
        (
            SpriteId::EmptyDiamond,
            resource_id!("minecraft:textures/gui/sprites/container/slot/diamond.png"),
            0.0,
        ),
        (
            SpriteId::EmptyEmerald,
            resource_id!("minecraft:textures/gui/sprites/container/slot/emerald.png"),
            0.0,
        ),
        (
            SpriteId::EmptyAmethystShard,
            resource_id!("minecraft:textures/gui/sprites/container/slot/amethyst_shard.png"),
            0.0,
        ),
        (
            SpriteId::EnchantmentSlot,
            resource_id!(
                "minecraft:textures/gui/sprites/container/enchanting_table/enchantment_slot.png"
            ),
            0.0,
        ),
        (
            SpriteId::EnchantmentSlotDisabled,
            resource_id!(
                "minecraft:textures/gui/sprites/container/enchanting_table/enchantment_slot_disabled.png"
            ),
            0.0,
        ),
        (
            SpriteId::EnchantmentSlotHighlighted,
            resource_id!(
                "minecraft:textures/gui/sprites/container/enchanting_table/enchantment_slot_highlighted.png"
            ),
            0.0,
        ),
        (
            SpriteId::EnchantmentLevel1,
            resource_id!("minecraft:textures/gui/sprites/container/enchanting_table/level_1.png"),
            0.0,
        ),
        (
            SpriteId::EnchantmentLevel2,
            resource_id!("minecraft:textures/gui/sprites/container/enchanting_table/level_2.png"),
            0.0,
        ),
        (
            SpriteId::EnchantmentLevel3,
            resource_id!("minecraft:textures/gui/sprites/container/enchanting_table/level_3.png"),
            0.0,
        ),
        (
            SpriteId::EnchantmentLevel1Disabled,
            resource_id!(
                "minecraft:textures/gui/sprites/container/enchanting_table/level_1_disabled.png"
            ),
            0.0,
        ),
        (
            SpriteId::EnchantmentLevel2Disabled,
            resource_id!(
                "minecraft:textures/gui/sprites/container/enchanting_table/level_2_disabled.png"
            ),
            0.0,
        ),
        (
            SpriteId::EnchantmentLevel3Disabled,
            resource_id!(
                "minecraft:textures/gui/sprites/container/enchanting_table/level_3_disabled.png"
            ),
            0.0,
        ),
        (
            SpriteId::EmptyLapisLazuli,
            resource_id!("minecraft:textures/gui/sprites/container/slot/lapis_lazuli.png"),
            0.0,
        ),
        (
            SpriteId::EmptyPotion,
            resource_id!("minecraft:textures/gui/sprites/container/slot/potion.png"),
            0.0,
        ),
        (
            SpriteId::EmptyBrewingFuel,
            resource_id!("minecraft:textures/gui/sprites/container/slot/brewing_fuel.png"),
            0.0,
        ),
        (
            SpriteId::BrewingFuelLength,
            resource_id!("minecraft:textures/gui/sprites/container/brewing_stand/fuel_length.png"),
            0.0,
        ),
        (
            SpriteId::BrewingProgress,
            resource_id!(
                "minecraft:textures/gui/sprites/container/brewing_stand/brew_progress.png"
            ),
            0.0,
        ),
        (
            SpriteId::BrewingBubbles,
            resource_id!("minecraft:textures/gui/sprites/container/brewing_stand/bubbles.png"),
            0.0,
        ),
        (
            SpriteId::CrafterDisabledSlot,
            resource_id!("minecraft:textures/gui/sprites/container/crafter/disabled_slot.png"),
            0.0,
        ),
        (
            SpriteId::CrafterPoweredRedstone,
            resource_id!("minecraft:textures/gui/sprites/container/crafter/powered_redstone.png"),
            0.0,
        ),
        (
            SpriteId::CrafterUnpoweredRedstone,
            resource_id!("minecraft:textures/gui/sprites/container/crafter/unpowered_redstone.png"),
            0.0,
        ),
        (
            SpriteId::FurnaceLitProgress,
            resource_id!("minecraft:textures/gui/sprites/container/furnace/lit_progress.png"),
            0.0,
        ),
        (
            SpriteId::FurnaceBurnProgress,
            resource_id!("minecraft:textures/gui/sprites/container/furnace/burn_progress.png"),
            0.0,
        ),
        (
            SpriteId::BlastFurnaceLitProgress,
            resource_id!("minecraft:textures/gui/sprites/container/blast_furnace/lit_progress.png"),
            0.0,
        ),
        (
            SpriteId::BlastFurnaceBurnProgress,
            resource_id!(
                "minecraft:textures/gui/sprites/container/blast_furnace/burn_progress.png"
            ),
            0.0,
        ),
        (
            SpriteId::SmokerLitProgress,
            resource_id!("minecraft:textures/gui/sprites/container/smoker/lit_progress.png"),
            0.0,
        ),
        (
            SpriteId::SmokerBurnProgress,
            resource_id!("minecraft:textures/gui/sprites/container/smoker/burn_progress.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookButton,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/button.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookButtonHighlighted,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/button_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::WidgetTextField,
            resource_id!("minecraft:textures/gui/sprites/widget/text_field.png"),
            1.0,
        ),
        (
            SpriteId::WidgetTextFieldHighlighted,
            resource_id!("minecraft:textures/gui/sprites/widget/text_field_highlighted.png"),
            1.0,
        ),
        (
            SpriteId::RecipeBookTab,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/tab.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookTabSelected,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/tab_selected.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookFilterEnabled,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/filter_enabled.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookFilterDisabled,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/filter_disabled.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookFilterEnabledHighlighted,
            resource_id!(
                "minecraft:textures/gui/sprites/recipe_book/filter_enabled_highlighted.png"
            ),
            0.0,
        ),
        (
            SpriteId::RecipeBookFilterDisabledHighlighted,
            resource_id!(
                "minecraft:textures/gui/sprites/recipe_book/filter_disabled_highlighted.png"
            ),
            0.0,
        ),
        (
            SpriteId::RecipeBookFurnaceFilterEnabled,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/furnace_filter_enabled.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookFurnaceFilterDisabled,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/furnace_filter_disabled.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookFurnaceFilterEnabledHighlighted,
            resource_id!(
                "minecraft:textures/gui/sprites/recipe_book/furnace_filter_enabled_highlighted.png"
            ),
            0.0,
        ),
        (
            SpriteId::RecipeBookFurnaceFilterDisabledHighlighted,
            resource_id!(
                "minecraft:textures/gui/sprites/recipe_book/furnace_filter_disabled_highlighted.png"
            ),
            0.0,
        ),
        (
            SpriteId::RecipeBookSlotCraftable,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/slot_craftable.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookSlotUncraftable,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/slot_uncraftable.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookSlotManyCraftable,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/slot_many_craftable.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookSlotManyUncraftable,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/slot_many_uncraftable.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookPageForward,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/page_forward.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookPageForwardHighlighted,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/page_forward_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookPageBackward,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/page_backward.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookPageBackwardHighlighted,
            resource_id!(
                "minecraft:textures/gui/sprites/recipe_book/page_backward_highlighted.png"
            ),
            0.0,
        ),
        (
            SpriteId::RecipeBookOverlay,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/overlay_recipe.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookCraftingOverlay,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/crafting_overlay.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookCraftingOverlayHighlighted,
            resource_id!(
                "minecraft:textures/gui/sprites/recipe_book/crafting_overlay_highlighted.png"
            ),
            0.0,
        ),
        (
            SpriteId::RecipeBookCraftingOverlayDisabled,
            resource_id!(
                "minecraft:textures/gui/sprites/recipe_book/crafting_overlay_disabled.png"
            ),
            0.0,
        ),
        (
            SpriteId::RecipeBookCraftingOverlayDisabledHighlighted,
            resource_id!(
                "minecraft:textures/gui/sprites/recipe_book/crafting_overlay_disabled_highlighted.png"
            ),
            0.0,
        ),
        (
            SpriteId::RecipeBookFurnaceOverlay,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/furnace_overlay.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookFurnaceOverlayHighlighted,
            resource_id!(
                "minecraft:textures/gui/sprites/recipe_book/furnace_overlay_highlighted.png"
            ),
            0.0,
        ),
        (
            SpriteId::RecipeBookFurnaceOverlayDisabled,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/furnace_overlay_disabled.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookFurnaceOverlayDisabledHighlighted,
            resource_id!(
                "minecraft:textures/gui/sprites/recipe_book/furnace_overlay_disabled_highlighted.png"
            ),
            0.0,
        ),
        (
            SpriteId::ButtonNormal,
            resource_id!("minecraft:textures/gui/sprites/widget/button.png"),
            3.0,
        ),
        (
            SpriteId::ButtonHover,
            resource_id!("minecraft:textures/gui/sprites/widget/button_highlighted.png"),
            3.0,
        ),
        (
            SpriteId::ButtonDisabled,
            resource_id!("minecraft:textures/gui/sprites/widget/button_disabled.png"),
            1.0,
        ),
        (
            SpriteId::SliderTrack,
            resource_id!("minecraft:textures/gui/sprites/widget/slider.png"),
            1.0,
        ),
        (
            SpriteId::SliderTrackHover,
            resource_id!("minecraft:textures/gui/sprites/widget/slider_highlighted.png"),
            1.0,
        ),
        (
            SpriteId::SliderHandle,
            resource_id!("minecraft:textures/gui/sprites/widget/slider_handle.png"),
            0.0,
        ),
        (
            SpriteId::SliderHandleHover,
            resource_id!("minecraft:textures/gui/sprites/widget/slider_handle_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::HeaderSeparator,
            resource_id!("minecraft:textures/gui/inworld_header_separator.png"),
            0.0,
        ),
        (
            SpriteId::FooterSeparator,
            resource_id!("minecraft:textures/gui/inworld_footer_separator.png"),
            0.0,
        ),
        (
            SpriteId::MenuBackground,
            resource_id!("minecraft:textures/gui/inworld_menu_background.png"),
            0.0,
        ),
        (
            SpriteId::BundleProgressBorder,
            resource_id!(
                "minecraft:textures/gui/sprites/container/bundle/bundle_progressbar_border.png"
            ),
            2.0,
        ),
        (
            SpriteId::BundleProgressFill,
            resource_id!(
                "minecraft:textures/gui/sprites/container/bundle/bundle_progressbar_fill.png"
            ),
            2.0,
        ),
        (
            SpriteId::BundleProgressFull,
            resource_id!(
                "minecraft:textures/gui/sprites/container/bundle/bundle_progressbar_full.png"
            ),
            2.0,
        ),
        (
            SpriteId::BundleSlotBackground,
            resource_id!("minecraft:textures/gui/sprites/container/bundle/slot_background.png"),
            0.0,
        ),
        (
            SpriteId::BundleSlotHighlightBack,
            resource_id!("minecraft:textures/gui/sprites/container/bundle/slot_highlight_back.png"),
            0.0,
        ),
        (
            SpriteId::BundleSlotHighlightFront,
            resource_id!(
                "minecraft:textures/gui/sprites/container/bundle/slot_highlight_front.png"
            ),
            0.0,
        ),
        (
            SpriteId::TooltipBackground,
            resource_id!("minecraft:textures/gui/sprites/tooltip/background.png"),
            9.0,
        ),
        (
            SpriteId::TooltipFrame,
            resource_id!("minecraft:textures/gui/sprites/tooltip/frame.png"),
            10.0,
        ),
        (
            SpriteId::Scroller,
            resource_id!("minecraft:textures/gui/sprites/widget/scroller.png"),
            1.0,
        ),
        (
            SpriteId::ScrollerBackground,
            resource_id!("minecraft:textures/gui/sprites/widget/scroller_background.png"),
            1.0,
        ),
        // `DialogScreen.WARNING_BUTTON_SPRITES` and `Checkbox`, all plain
        // 20x20 blits.
        (
            SpriteId::WarningButton,
            resource_id!("minecraft:textures/gui/sprites/dialog/warning_button.png"),
            0.0,
        ),
        (
            SpriteId::WarningButtonHighlighted,
            resource_id!("minecraft:textures/gui/sprites/dialog/warning_button_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::Checkbox,
            resource_id!("minecraft:textures/gui/sprites/widget/checkbox.png"),
            0.0,
        ),
        (
            SpriteId::CheckboxHighlighted,
            resource_id!("minecraft:textures/gui/sprites/widget/checkbox_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::CheckboxSelected,
            resource_id!("minecraft:textures/gui/sprites/widget/checkbox_selected.png"),
            0.0,
        ),
        (
            SpriteId::CheckboxSelectedHighlighted,
            resource_id!("minecraft:textures/gui/sprites/widget/checkbox_selected_highlighted.png"),
            0.0,
        ),
        // Eternal: 26.4 dropped the friends overlay's tab, remove and
        // tutorial-toast sprites; the reworked Friends screen draws with
        // vanilla's widget sprites instead.
        // `CommonButtons` icons for the title screen's bottom row.
        (
            SpriteId::IconFriends,
            resource_id!("minecraft:textures/gui/sprites/friends/friends.png"),
            0.0,
        ),
        (
            SpriteId::IconLanguage,
            resource_id!("minecraft:textures/gui/sprites/icon/language.png"),
            0.0,
        ),
        (
            SpriteId::IconAccessibility,
            resource_id!("minecraft:textures/gui/sprites/icon/accessibility.png"),
            0.0,
        ),
        (
            SpriteId::FriendsIllustration,
            resource_id!("minecraft:textures/gui/sprites/friends/illustrations_00.png"),
            0.0,
        ),
        (
            SpriteId::FriendsAccept,
            resource_id!("minecraft:textures/gui/sprites/friends/accept.png"),
            0.0,
        ),
        (
            SpriteId::FriendsReject,
            resource_id!("minecraft:textures/gui/sprites/friends/reject.png"),
            0.0,
        ),
        (
            SpriteId::FriendsCancel,
            resource_id!("minecraft:textures/gui/sprites/friends/cancel.png"),
            0.0,
        ),
        (
            SpriteId::Ping1,
            resource_id!("minecraft:textures/gui/sprites/icon/ping_1.png"),
            0.0,
        ),
        (
            SpriteId::Ping2,
            resource_id!("minecraft:textures/gui/sprites/icon/ping_2.png"),
            0.0,
        ),
        (
            SpriteId::Ping3,
            resource_id!("minecraft:textures/gui/sprites/icon/ping_3.png"),
            0.0,
        ),
        (
            SpriteId::Ping4,
            resource_id!("minecraft:textures/gui/sprites/icon/ping_4.png"),
            0.0,
        ),
        (
            SpriteId::Ping5,
            resource_id!("minecraft:textures/gui/sprites/icon/ping_5.png"),
            0.0,
        ),
        (
            SpriteId::PingUnknown,
            resource_id!("minecraft:textures/gui/sprites/icon/ping_unknown.png"),
            0.0,
        ),
        (
            SpriteId::ServerJoin,
            resource_id!("minecraft:textures/gui/sprites/server_list/join.png"),
            0.0,
        ),
        (
            SpriteId::Tab,
            resource_id!("minecraft:textures/gui/sprites/widget/tab.png"),
            2.0,
        ),
        (
            SpriteId::TabHighlighted,
            resource_id!("minecraft:textures/gui/sprites/widget/tab_highlighted.png"),
            2.0,
        ),
        (
            SpriteId::TabSelected,
            resource_id!("minecraft:textures/gui/sprites/widget/tab_selected.png"),
            2.0,
        ),
        (
            SpriteId::TabSelectedHighlighted,
            resource_id!("minecraft:textures/gui/sprites/widget/tab_selected_highlighted.png"),
            2.0,
        ),
        (
            SpriteId::WorldJoin,
            resource_id!("minecraft:textures/gui/sprites/world_list/join.png"),
            0.0,
        ),
        (
            SpriteId::WorldJoinHighlighted,
            resource_id!("minecraft:textures/gui/sprites/world_list/join_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::WorldError,
            resource_id!("minecraft:textures/gui/sprites/world_list/error.png"),
            0.0,
        ),
        (
            SpriteId::WorldErrorHighlighted,
            resource_id!("minecraft:textures/gui/sprites/world_list/error_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::ServerJoinHighlighted,
            resource_id!("minecraft:textures/gui/sprites/server_list/join_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::ServerMoveUp,
            resource_id!("minecraft:textures/gui/sprites/server_list/move_up.png"),
            0.0,
        ),
        (
            SpriteId::ServerMoveUpHighlighted,
            resource_id!("minecraft:textures/gui/sprites/server_list/move_up_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::ServerMoveDown,
            resource_id!("minecraft:textures/gui/sprites/server_list/move_down.png"),
            0.0,
        ),
        (
            SpriteId::ServerMoveDownHighlighted,
            resource_id!("minecraft:textures/gui/sprites/server_list/move_down_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::UnknownServer,
            resource_id!("minecraft:textures/misc/unknown_server.png"),
            0.0,
        ),
        (
            SpriteId::Pinging1,
            resource_id!("minecraft:textures/gui/sprites/server_list/pinging_1.png"),
            0.0,
        ),
        (
            SpriteId::Pinging2,
            resource_id!("minecraft:textures/gui/sprites/server_list/pinging_2.png"),
            0.0,
        ),
        (
            SpriteId::Pinging3,
            resource_id!("minecraft:textures/gui/sprites/server_list/pinging_3.png"),
            0.0,
        ),
        (
            SpriteId::Pinging4,
            resource_id!("minecraft:textures/gui/sprites/server_list/pinging_4.png"),
            0.0,
        ),
        (
            SpriteId::Pinging5,
            resource_id!("minecraft:textures/gui/sprites/server_list/pinging_5.png"),
            0.0,
        ),
        (
            SpriteId::Incompatible,
            resource_id!("minecraft:textures/gui/sprites/server_list/incompatible.png"),
            0.0,
        ),
        (
            SpriteId::Unreachable,
            resource_id!("minecraft:textures/gui/sprites/server_list/unreachable.png"),
            0.0,
        ),
        (
            SpriteId::CreativeScroller,
            resource_id!(
                "minecraft:textures/gui/sprites/container/creative_inventory/scroller.png"
            ),
            0.0,
        ),
        (
            SpriteId::CreativeScrollerDisabled,
            resource_id!(
                "minecraft:textures/gui/sprites/container/creative_inventory/scroller_disabled.png"
            ),
            0.0,
        ),
        (
            SpriteId::ChatModified,
            resource_id!("minecraft:textures/gui/sprites/icon/chat_modified.png"),
            0.0,
        ),
        (
            SpriteId::ToastAdvancement,
            resource_id!("minecraft:textures/gui/sprites/toast/advancement.png"),
            0.0,
        ),
        (
            SpriteId::ToastRecipe,
            resource_id!("minecraft:textures/gui/sprites/toast/recipe.png"),
            0.0,
        ),
        (
            SpriteId::ToastSystem,
            resource_id!("minecraft:textures/gui/sprites/toast/system.png"),
            4.0,
        ),
        (
            SpriteId::ToastTutorial,
            resource_id!("minecraft:textures/gui/sprites/toast/tutorial.png"),
            3.0,
        ),
        (
            SpriteId::ToastMovementKeys,
            resource_id!("minecraft:textures/gui/sprites/toast/movement_keys.png"),
            0.0,
        ),
        (
            SpriteId::ToastMouse,
            resource_id!("minecraft:textures/gui/sprites/toast/mouse.png"),
            0.0,
        ),
        (
            SpriteId::ToastTree,
            resource_id!("minecraft:textures/gui/sprites/toast/tree.png"),
            0.0,
        ),
        (
            SpriteId::ToastRecipeBook,
            resource_id!("minecraft:textures/gui/sprites/toast/recipe_book.png"),
            0.0,
        ),
        (
            SpriteId::ToastWoodenPlanks,
            resource_id!("minecraft:textures/gui/sprites/toast/wooden_planks.png"),
            0.0,
        ),
        (
            SpriteId::ToastRightClick,
            resource_id!("minecraft:textures/gui/sprites/toast/right_click.png"),
            0.0,
        ),
    ];

    let effect_icons = eternal_core::mob_effect::MOB_EFFECTS
        .iter()
        .enumerate()
        .map(|(i, info)| {
            (
                SpriteId::MobEffect(i as u8),
                ResourceId::from_parts(
                    "minecraft",
                    &format!("textures/mob_effect/{}.png", info.name),
                )
                .expect("valid effect icon resource ID"),
                0.0,
            )
        });
    let banner_patterns = eternal_game::player::menu_rules::BANNER_PATTERN_ASSETS
        .iter()
        .enumerate()
        .map(|(i, name)| {
            (
                SpriteId::BannerPattern(i as u8),
                ResourceId::from_parts("minecraft", &format!("textures/entity/banner/{name}.png"))
                    .expect("valid banner pattern resource ID"),
                0.0,
            )
        });
    let mut boss_bar_sprites: Vec<(SpriteId, ResourceId, f32)> = Vec::new();
    let mut boss_bar_sprite = |id: SpriteId, name: &str, kind: &str| {
        boss_bar_sprites.push((
            id,
            ResourceId::from_parts(
                "minecraft",
                &format!("textures/gui/sprites/boss_bar/{name}_{kind}.png"),
            )
            .expect("valid boss bar resource ID"),
            0.0,
        ));
    };
    let colors = ["pink", "blue", "red", "green", "yellow", "purple", "white"];
    for (i, name) in colors.iter().enumerate() {
        boss_bar_sprite(SpriteId::BossBarBackground(i as u8), name, "background");
        boss_bar_sprite(SpriteId::BossBarProgress(i as u8), name, "progress");
    }
    let notches = ["notched_6", "notched_10", "notched_12", "notched_20"];
    for (i, name) in notches.iter().enumerate() {
        boss_bar_sprite(
            SpriteId::BossBarNotchedBackground(i as u8),
            name,
            "background",
        );
        boss_bar_sprite(SpriteId::BossBarNotchedProgress(i as u8), name, "progress");
    }
    let mut images: Vec<(SpriteId, Vec<u8>, u32, u32, f32)> = Vec::new();
    let sign_sprites = eternal_game::world::block_entity::SIGN_WOOD_NAMES
        .iter()
        .enumerate()
        .flat_map(|(i, name)| {
            [
                (
                    SpriteId::Sign(i as u8),
                    ResourceId::from_parts("minecraft", &format!("textures/gui/signs/{name}.png"))
                        .expect("valid sign resource ID"),
                    0.0,
                ),
                (
                    SpriteId::HangingSign(i as u8),
                    ResourceId::from_parts(
                        "minecraft",
                        &format!("textures/gui/hanging_signs/{name}.png"),
                    )
                    .expect("valid hanging sign resource ID"),
                    0.0,
                ),
            ]
        });
    // Eternal: the bytes read in order, then decoded in parallel (about 50
    // ms of a resource swap on one thread).
    let read: Vec<_> = sprites
        .into_iter()
        .chain(effect_icons)
        .chain(banner_patterns)
        .chain(boss_bar_sprites)
        .chain(advancement_sprites())
        .chain(statistics_sprites())
        .chain(sign_sprites)
        .map(|(id, asset_key, border)| {
            let bytes = eternal_resources::assets::resource_bytes(resources, &asset_key);
            (id, asset_key, border, bytes)
        })
        .collect();
    let decoded: Vec<_> = {
        use rayon::prelude::*;
        read.into_par_iter()
            .map(|(id, asset_key, border, bytes)| {
                let image = bytes
                    .map_err(image::ImageError::IoError)
                    .and_then(|bytes| eternal_resources::assets::load_image_bytes(&bytes));
                match image {
                    Ok(img) => {
                        let rgba = img.to_rgba8();
                        let (w, h) = (rgba.width(), rgba.height());
                        (id, rgba.into_raw(), w, h, border)
                    }
                    Err(e) => {
                        tracing::warn!("Failed to load sprite {asset_key}: {e}");
                        (id, vec![255, 0, 255, 255], 1, 1, 0.0)
                    }
                }
            })
            .collect()
    };
    images.extend(decoded);

    // `DefaultPlayerSkin`'s faces: each 8x8 face composited with its hat.
    for (index, texture) in default_skin::TEXTURES.iter().enumerate() {
        let id = SpriteId::DefaultHead(index as u8);
        let face = load_resource_image(resources, &texture[0])
            .map_err(|e| e.to_string())
            .and_then(|img| {
                let rgba = img.to_rgba8();
                extract_face_8x8(rgba.as_raw(), rgba.width(), rgba.height())
                    .ok_or_else(|| format!("too small: {}x{}", rgba.width(), rgba.height()))
            });
        match face {
            Ok(face) => images.push((id, face, 8, 8, 0.0)),
            Err(e) => {
                tracing::warn!("Failed to load default skin {}: {e}", texture[0]);
                images.push((id, vec![255, 0, 255, 255], 1, 1, 0.0));
            }
        }
    }

    // Locator bar background: pre-tile the 12x5 nine-slice (borders L/R 5,
    // 2px center repeated) to its fixed 182x5 draw size.
    let locator_bg_image = load_resource_image(
        resources,
        &resource_id!("minecraft:textures/gui/sprites/hud/locator_bar_background.png"),
    );
    match locator_bg_image {
        Ok(img) => {
            let rgba = img.to_rgba8();
            if rgba.width() == 12 && rgba.height() == 5 {
                let src = rgba.as_raw();
                let mut out = vec![0u8; 182 * 5 * 4];
                for y in 0..5usize {
                    let row = |x: usize| (y * 12 + x) * 4;
                    let dst_row = y * 182 * 4;
                    out[dst_row..dst_row + 5 * 4].copy_from_slice(&src[row(0)..row(5)]);
                    for rep in 0..86usize {
                        let dst = dst_row + (5 + rep * 2) * 4;
                        out[dst..dst + 2 * 4].copy_from_slice(&src[row(5)..row(7)]);
                    }
                    let dst = dst_row + 177 * 4;
                    out[dst..dst + 5 * 4].copy_from_slice(&src[row(7)..row(12)]);
                }
                images.push((SpriteId::LocatorBarBackground, out, 182, 5, 0.0));
            } else {
                tracing::warn!(
                    "Unexpected locator bar background size: {}x{}",
                    rgba.width(),
                    rgba.height()
                );
                let (w, h) = (rgba.width(), rgba.height());
                images.push((SpriteId::LocatorBarBackground, rgba.into_raw(), w, h, 0.0));
            }
        }
        Err(e) => {
            tracing::warn!("Failed to load locator bar background: {e}");
            images.push((
                SpriteId::LocatorBarBackground,
                vec![255, 0, 255, 255],
                1,
                1,
                0.0,
            ));
        }
    }

    // Locator arrows: each 7x10 strip holds two 7x5 animation frames.
    for (frame0, frame1, asset_key) in [
        (
            SpriteId::LocatorArrowUp0,
            SpriteId::LocatorArrowUp1,
            resource_id!("minecraft:textures/gui/sprites/hud/locator_bar_arrow_up.png"),
        ),
        (
            SpriteId::LocatorArrowDown0,
            SpriteId::LocatorArrowDown1,
            resource_id!("minecraft:textures/gui/sprites/hud/locator_bar_arrow_down.png"),
        ),
    ] {
        let frames = match load_resource_image(resources, &asset_key) {
            Ok(img) => {
                let rgba = img.to_rgba8();
                if rgba.width() == 7 && rgba.height() == 10 {
                    let src = rgba.into_raw();
                    let frame_bytes = 7 * 5 * 4;
                    Some((src[..frame_bytes].to_vec(), src[frame_bytes..].to_vec()))
                } else {
                    tracing::warn!(
                        "Unexpected locator arrow size {}x{} for {asset_key}",
                        rgba.width(),
                        rgba.height()
                    );
                    None
                }
            }
            Err(e) => {
                tracing::warn!("Failed to load locator arrow {asset_key}: {e}");
                None
            }
        };
        match frames {
            Some((f0, f1)) => {
                images.push((frame0, f0, 7, 5, 0.0));
                images.push((frame1, f1, 7, 5, 0.0));
            }
            None => {
                for id in [frame0, frame1] {
                    images.push((id, vec![255, 0, 255, 255], 1, 1, 0.0));
                }
            }
        }
    }

    // Placeholder for unknown waypoint styles (vanilla shows missingno).
    images.push((
        SpriteId::LocatorDotMissing,
        vec![255, 0, 255, 255],
        1,
        1,
        0.0,
    ));

    // Container backgrounds live in a 256x256 atlas; crop out the used region
    // from texel `src` (vanilla's blit `u`, `v`).
    for (id, path, src, max_w, max_h) in [
        (
            SpriteId::RecipeBookBackground,
            resource_id!("minecraft:textures/gui/recipe_book.png"),
            (1, 1),
            147,
            166,
        ),
        (
            SpriteId::InventoryBackground,
            resource_id!("minecraft:textures/gui/container/inventory.png"),
            (0, 0),
            INV_TEX_W,
            INV_TEX_H,
        ),
        (
            SpriteId::CraftingTableBackground,
            resource_id!("minecraft:textures/gui/container/crafting_table.png"),
            (0, 0),
            INV_TEX_W,
            INV_TEX_H,
        ),
        (
            SpriteId::FurnaceBackground,
            resource_id!("minecraft:textures/gui/container/furnace.png"),
            (0, 0),
            INV_TEX_W,
            INV_TEX_H,
        ),
        (
            SpriteId::BlastFurnaceBackground,
            resource_id!("minecraft:textures/gui/container/blast_furnace.png"),
            (0, 0),
            INV_TEX_W,
            INV_TEX_H,
        ),
        (
            SpriteId::SmokerBackground,
            resource_id!("minecraft:textures/gui/container/smoker.png"),
            (0, 0),
            INV_TEX_W,
            INV_TEX_H,
        ),
        (
            SpriteId::Generic54Top,
            resource_id!("minecraft:textures/gui/container/generic_54.png"),
            (0, 0),
            INV_TEX_W,
            125,
        ),
        (
            SpriteId::Generic54Bottom,
            resource_id!("minecraft:textures/gui/container/generic_54.png"),
            (0, 126),
            INV_TEX_W,
            96,
        ),
        (
            SpriteId::ShulkerBoxBackground,
            resource_id!("minecraft:textures/gui/container/shulker_box.png"),
            (0, 0),
            INV_TEX_W,
            167,
        ),
        (
            SpriteId::HopperBackground,
            resource_id!("minecraft:textures/gui/container/hopper.png"),
            (0, 0),
            INV_TEX_W,
            133,
        ),
        (
            SpriteId::DispenserBackground,
            resource_id!("minecraft:textures/gui/container/dispenser.png"),
            (0, 0),
            INV_TEX_W,
            INV_TEX_H,
        ),
        (
            SpriteId::BrewingStandBackground,
            resource_id!("minecraft:textures/gui/container/brewing_stand.png"),
            (0, 0),
            INV_TEX_W,
            INV_TEX_H,
        ),
        (
            SpriteId::CrafterBackground,
            resource_id!("minecraft:textures/gui/container/crafter.png"),
            (0, 0),
            INV_TEX_W,
            INV_TEX_H,
        ),
        (
            SpriteId::AnvilBackground,
            resource_id!("minecraft:textures/gui/container/anvil.png"),
            (0, 0),
            INV_TEX_W,
            INV_TEX_H,
        ),
        (
            SpriteId::SmithingBackground,
            resource_id!("minecraft:textures/gui/container/smithing.png"),
            (0, 0),
            INV_TEX_W,
            INV_TEX_H,
        ),
        (
            SpriteId::GrindstoneBackground,
            resource_id!("minecraft:textures/gui/container/grindstone.png"),
            (0, 0),
            176,
            166,
        ),
        (
            SpriteId::LoomBackground,
            resource_id!("minecraft:textures/gui/container/loom.png"),
            (0, 0),
            176,
            166,
        ),
        (
            SpriteId::CartographyBackground,
            resource_id!("minecraft:textures/gui/container/cartography_table.png"),
            (0, 0),
            176,
            166,
        ),
        (
            SpriteId::BeaconBackground,
            resource_id!("minecraft:textures/gui/container/beacon.png"),
            (0, 0),
            230,
            219,
        ),
        (
            SpriteId::HorseBackground,
            resource_id!("minecraft:textures/gui/container/horse.png"),
            (0, 0),
            176,
            166,
        ),
        (
            SpriteId::NautilusBackground,
            resource_id!("minecraft:textures/gui/container/nautilus.png"),
            (0, 0),
            176,
            166,
        ),
        (
            SpriteId::StonecutterBackground,
            resource_id!("minecraft:textures/gui/container/stonecutter.png"),
            (0, 0),
            INV_TEX_W,
            INV_TEX_H,
        ),
        (
            SpriteId::VillagerBackground,
            resource_id!("minecraft:textures/gui/container/villager.png"),
            (0, 0),
            276,
            166,
        ),
        (
            SpriteId::BookBackground,
            resource_id!("minecraft:textures/gui/book.png"),
            (0, 0),
            192,
            192,
        ),
        (
            SpriteId::EnchantingTableBackground,
            resource_id!("minecraft:textures/gui/container/enchanting_table.png"),
            (0, 0),
            INV_TEX_W,
            INV_TEX_H,
        ),
        (
            SpriteId::CreativeItemsBackground,
            resource_id!("minecraft:textures/gui/container/creative_inventory/tab_items.png"),
            (0, 0),
            195,
            136,
        ),
        (
            SpriteId::CreativeSearchBackground,
            resource_id!("minecraft:textures/gui/container/creative_inventory/tab_item_search.png"),
            (0, 0),
            195,
            136,
        ),
        (
            SpriteId::CreativeInventoryBackground,
            resource_id!("minecraft:textures/gui/container/creative_inventory/tab_inventory.png"),
            (0, 0),
            195,
            136,
        ),
        // Frame 0 of the animated portal strip, stretched full-screen by the
        // portal camera overlay. TODO: animate.
        (
            SpriteId::NetherPortal,
            resource_id!("minecraft:textures/block/nether_portal.png"),
            (0, 0),
            16,
            16,
        ),
    ] {
        match load_resource_image(resources, &path) {
            Ok(img) => {
                let rgba = img.to_rgba8();
                let (src_x, src_y) = src;
                let full_w = rgba.width();
                let crop_w = max_w.min(full_w.saturating_sub(src_x));
                let crop_h = max_h.min(rgba.height().saturating_sub(src_y));
                let mut cropped = vec![0u8; (crop_w * crop_h * 4) as usize];
                for y in 0..crop_h {
                    let src_off = (((src_y + y) * full_w + src_x) * 4) as usize;
                    let dst_off = (y * crop_w * 4) as usize;
                    let row_bytes = (crop_w * 4) as usize;
                    cropped[dst_off..dst_off + row_bytes]
                        .copy_from_slice(&rgba.as_raw()[src_off..src_off + row_bytes]);
                }
                images.push((id, cropped, crop_w, crop_h, 0.0));
            }
            Err(e) => {
                tracing::warn!("Failed to load sprite {id:?}: {e}");
                images.push((id, vec![255, 0, 255, 255], 1, 1, 0.0));
            }
        }
    }

    for (row_idx, row_name) in ["top", "bottom"].iter().enumerate() {
        for (state_idx, state_name) in ["unselected", "selected"].iter().enumerate() {
            for col in 1..=7u32 {
                let id = CREATIVE_TAB_SPRITES[row_idx][state_idx][(col - 1) as usize];
                let asset_key = ResourceId::from_parts("minecraft", &format!(
                    "textures/gui/sprites/container/creative_inventory/tab_{row_name}_{state_name}_{col}.png"
                )).expect("valid creative tab resource ID");
                match load_resource_image(resources, &asset_key) {
                    Ok(img) => {
                        let rgba = img.to_rgba8();
                        let w = rgba.width();
                        let h = rgba.height();
                        images.push((id, rgba.into_raw(), w, h, 0.0));
                    }
                    Err(e) => {
                        tracing::warn!("Failed to load creative tab sprite {asset_key}: {e}");
                        images.push((id, vec![255, 0, 255, 255], 1, 1, 0.0));
                    }
                }
            }
        }
    }

    // `LogoRenderer` blits only the top 44/64 of minecraft.png and 14/16 of
    // edition.png. Both are supersampled, so crop by fraction; a row-major
    // prefix is contiguous, so it's a truncate.
    for (id, image, logical_h, used_h) in [
        (
            SpriteId::MinecraftLogo,
            load_resource_image(
                resources,
                &resource_id!("minecraft:textures/gui/title/minecraft.png"),
            ),
            64u32,
            44u32,
        ),
        (
            SpriteId::MinecraftEdition,
            load_resource_image(resources, &resource_id!("pomme:gui/title/edition.png")),
            16,
            14,
        ),
        (
            SpriteId::JavaEdition,
            load_resource_image(
                resources,
                &resource_id!("minecraft:textures/gui/title/edition.png"),
            ),
            16,
            14,
        ),
        // Eternal: drawn where `minecraft.png` is, so cropped the same way.
        (
            SpriteId::EternalTitle,
            load_resource_image(
                resources,
                &resource_id!("pomme:gui/title/eternal_title.png"),
            ),
            64,
            44,
        ),
    ] {
        match image {
            Ok(img) => {
                let rgba = img.to_rgba8();
                let (w, h) = (rgba.width(), rgba.height());
                let used = (h * used_h).div_ceil(logical_h).min(h);
                let mut raw = rgba.into_raw();
                raw.truncate((w * used * 4) as usize);
                images.push((id, raw, w, used, 0.0));
            }
            Err(e) => {
                tracing::warn!("Failed to load title sprite {id:?}: {e}");
                images.push((id, vec![255, 0, 255, 255], 1, 1, 0.0));
            }
        }
    }

    if let Some(logo) = pomme_logo {
        images.push((
            SpriteId::PommeLogo,
            logo.as_raw().clone(),
            logo.width(),
            logo.height(),
            0.0,
        ));
    }

    // The Bedrock title draws at 55% of the screen width, 1056 px at 1080p, so
    // 1024 keeps the NEAREST sampler close to 1:1 there.
    const BEDROCK_TITLE_W: u32 = 1024;
    {
        let title = eternal_resources::assets::resource_bytes(
            resources,
            &resource_id!("bedrock:title.png"),
        )
        .map_err(image::ImageError::IoError)
        .and_then(|bytes| {
            super::sprites::downscaled_cached("bedrock_title", &bytes, BEDROCK_TITLE_W, None)
        });
        match title {
            Ok(img) => {
                let h = img.height();
                images.push((
                    SpriteId::BedrockTitle,
                    img.into_raw(),
                    BEDROCK_TITLE_W,
                    h,
                    0.0,
                ));
            }
            Err(e) => tracing::debug!("No Bedrock title yet: {e}"),
        }
        for (id, stem) in BEDROCK_SPRITES {
            let resource_id = bedrock_ui_id(stem, "png");
            match load_resource_image(resources, &resource_id) {
                Ok(img) => {
                    let rgba = img.to_rgba8();
                    let (w, h) = (rgba.width(), rgba.height());
                    images.push((
                        id,
                        rgba.into_raw(),
                        w,
                        h,
                        bedrock_nine_slice(resources, stem),
                    ));
                }
                Err(e) => tracing::debug!("No Bedrock sprite {stem} yet: {e}"),
            }
        }
    }

    let sizes: Vec<(u32, u32)> = images.iter().map(|sprite| (sprite.2, sprite.3)).collect();
    let max_size = util::max_texture_size();
    let (atlas_size, placements, all_fit) = packing::fit_atlas_size(&sizes, SPRITE_PAD, max_size);

    if !all_fit {
        let dropped: Vec<SpriteId> = images
            .iter()
            .zip(&placements)
            .filter(|(_, placement)| placement.is_none())
            .map(|(sprite, _)| sprite.0)
            .collect();
        // Vanilla throws `StitcherException` here and turns it into a crash
        // report. A dropped sprite renders as nothing at all, which is far
        // harder to notice, so shout in release and hard-fail in dev.
        tracing::error!(
            "Sprite atlas overflowed the {max_size}px cap; {} sprites will not \
             render: {dropped:?}",
            dropped.len()
        );
        debug_assert!(all_fit, "sprite atlas dropped {dropped:?}");
    }

    // Eternal: the shelves fill the square from the top, so the rows below
    // the last one hold nothing; the texture stops at the last sprite's
    // gutter (about a fifth of a 2048 square, 3 MiB, with vanilla's GUI).
    let atlas_height = images
        .iter()
        .zip(&placements)
        .filter_map(|(sprite, &placement)| placement.map(|(_, y)| y + sprite.3 + SPRITE_PAD))
        .max()
        .unwrap_or(1)
        .clamp(1, atlas_size);
    let mut pixels = vec![0u8; util::rgba_len(atlas_size, atlas_height)];
    let mut regions = HashMap::new();
    let inv_w = 1.0 / atlas_size as f32;
    let inv_h = 1.0 / atlas_height as f32;

    for ((id, data, w, h, border), placement) in images.iter().zip(&placements) {
        let Some((x, y)) = *placement else { continue };

        blit_image(&mut pixels, atlas_size, data, *w, x, y, *w, *h);

        regions.insert(
            *id,
            SpriteRegion {
                u0: x as f32 * inv_w,
                v0: y as f32 * inv_h,
                u1: (x + w) as f32 * inv_w,
                v1: (y + h) as f32 * inv_h,
                src_w: *w as f32,
                src_h: *h as f32,
                nine_slice_border: *border,
            },
        );
    }

    tracing::debug!(
        "Sprite atlas: {atlas_size}x{atlas_height} for {} sprites",
        regions.len()
    );

    // `upload_image` copies `width * height * 4` bytes regardless of the
    // staging buffer's length, so `pixels` has to stay sized off the packed
    // `atlas_size` and `atlas_height` above; feeding the upload a size of its
    // own would read past it.
    (
        SpriteAtlas { regions },
        AtlasImage {
            pixels,
            width: atlas_size,
            height: atlas_height,
        },
    )
}

pub(super) fn load_overlay_rgba(
    resources: &dyn ResourceManager,
    asset_key: &ResourceId,
) -> (Vec<u8>, u32, u32) {
    match load_resource_image(resources, asset_key) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            let (w, h) = (rgba.width(), rgba.height());
            (rgba.into_raw(), w, h)
        }
        Err(e) => {
            tracing::warn!("Failed to load overlay texture {asset_key}: {e}");
            (vec![255, 0, 255, 255], 1, 1)
        }
    }
}
