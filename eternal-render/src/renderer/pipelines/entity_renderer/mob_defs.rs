//! Blend modes, animation types and the table of every mob's model, textures
//! and variants.

#[allow(unused_imports)]
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BlendMode {
    Opaque,
    /// Opaque with backface culling (vanilla `entityCutoutCull`) — used by
    /// meshes with coplanar zero-depth quads (bat wings).
    OpaqueCulled,
    Translucent,
    /// Same blend as `Translucent` but keeps depth writes (vanilla
    /// `entityTranslucent` vs `EYES`).
    TranslucentDepthWrite,
    /// `TranslucentDepthWrite` with backface culling (vanilla
    /// `entityTranslucentCull`): an invisible mob the viewer sees through.
    TranslucentCulled,
    Additive,
    /// Depth writes only (`RenderTypes.waterMask`).
    WaterMask,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AnimationType {
    Quadruped,
    Chicken,
    Humanoid,
    Enderman,
    Zombie,
    Skeleton,
    Spider,
    Silverfish,
    Endermite,
    // Eternal
    Tadpole,
    EndCrystal,
    Villager,
    Illager,
    Phantom,
    Guardian,
    Creaking,
    Warden,
    Witch,
    Wolf,
    /// Cat and ocelot (ocelots only drive the crouch/sprint inputs).
    Feline,
    Rabbit,
    /// Horse family; the hook set is derived from (entity kind, is_baby).
    Equine,
    Squid,
    Bat,
    Sniffer,
    Allay,
    SnowGolem,
    CopperGolem,
    Axolotl,
    PolarBear,
    Fox,
    Panda,
    Armadillo,
    /// Keyframe idle (`BreezeModel`).
    Breeze,
    /// Camel and camel husk: head look, walk and the sitting pose.
    Camel,
    /// Walk, swim and the water idle (`FrogModel`).
    Frog,
    /// Nautilus and zombie nautilus: body turn and swim (`NautilusModel`).
    Nautilus,
    Ravager,
    Vex,
    Goat,
    /// Hoglin and zoglin.
    Hoglin,
    EnderDragon,
    Wither,
    /// Ghast and happy ghast tentacles, plus the happy ghast's harness poses.
    Ghast,
    /// Blaze rod rings and head look.
    Blaze,
    Strider,
    /// Piglin and brute (`PiglinModel`), or the zombified piglin
    /// (`ZombifiedPiglinModel`).
    Piglin,
    Bee,
    Parrot,
    Dolphin,
    Turtle,
    /// Cod, salmon, tropical fish, pufferfish.
    Fish,
    Golem,
    /// Paddles (`AbstractBoatModel.setupAnim`).
    Boat,
    /// The landing quiver (`ArrowModel.setupAnim`).
    Arrow,
    /// The synced poses (`ArmorStandModel.setupAnim`).
    ArmorStand,
    /// Slices spread by the squish (`MagmaCubeModel.setupAnim`).
    MagmaCube,
    /// No part animation (slime — size/squish live in the body transform).
    Static,
}

pub(super) struct VariantDef {
    pub(super) model: BakedEntityModel,
    /// Outer slice: one entry per texture variant (variant_index). Inner slice:
    /// fallback chain of resource IDs.
    pub(super) tex_variants: &'static [&'static [ResourceId]],
    pub(super) tex_size: u32,
    pub(super) overlay_kind: OverlayKind,
    pub(super) invisible_outline: bool,
}

pub(super) struct MobDef {
    pub(super) kind: EntityKind,
    pub(super) anim: AnimationType,
    pub(super) adult: Vec<VariantDef>,
    pub(super) baby: Option<VariantDef>,
    pub(super) adult_overlays: Vec<VariantDef>,
    pub(super) baby_overlays: Vec<VariantDef>,
}

pub(super) fn mob_definitions() -> Vec<MobDef> {
    // One single-fallback texture entry per name under an entity texture dir.
    macro_rules! tex_table {
        ($dir:expr => $($name:literal),+ $(,)?) => {
            &[$(&[resource_id!(concat!("minecraft:textures/entity/", $dir, "/", $name, ".png"))]),+]
        };
    }
    // The villager and zombie-villager overlay dirs ship identical
    // registry-ordered file names; each list is written once here and both
    // mobs' tables expand from it. Types index by the builtin VillagerKind
    // registry order, professions by VillagerProfession order minus "none"
    // (which has no texture), levels by profession level 1-5 minus one.
    macro_rules! villager_type_table {
        ($dir:expr) => {
            tex_table!($dir => "desert", "jungle", "plains", "savanna", "snow", "swamp", "taiga")
        };
    }
    macro_rules! villager_profession_table {
        ($dir:expr) => {
            tex_table!($dir => "armorer", "butcher", "cartographer", "cleric", "farmer",
                "fisherman", "fletcher", "leatherworker", "librarian", "mason", "nitwit",
                "shepherd", "toolsmith", "weaponsmith")
        };
    }
    macro_rules! villager_level_table {
        ($dir:expr) => {
            tex_table!($dir => "stone", "iron", "gold", "emerald", "diamond")
        };
    }

    const PIG_ADULT_TEX: &[&[ResourceId]] = &[&[
        resource_id!("minecraft:textures/entity/pig/pig_temperate.png"),
        resource_id!("minecraft:textures/entity/pig/temperate_pig.png"),
    ]];
    const PIG_BABY_TEX: &[&[ResourceId]] = &[&[resource_id!(
        "minecraft:textures/entity/pig/pig_temperate_baby.png"
    )]];
    const COW_ADULT_TEX: &[&[ResourceId]] = &[
        &[
            resource_id!("minecraft:textures/entity/cow/cow_temperate.png"),
            resource_id!("minecraft:textures/entity/cow/cow.png"),
        ],
        &[resource_id!("minecraft:textures/entity/cow/cow_cold.png")],
        &[resource_id!("minecraft:textures/entity/cow/cow_warm.png")],
    ];
    const COW_BABY_TEX: &[&[ResourceId]] = &[
        &[resource_id!(
            "minecraft:textures/entity/cow/cow_temperate_baby.png"
        )],
        &[resource_id!(
            "minecraft:textures/entity/cow/cow_cold_baby.png"
        )],
        &[resource_id!(
            "minecraft:textures/entity/cow/cow_warm_baby.png"
        )],
    ];
    // The two normal-mesh variants share one VariantDef, the cold mesh gets
    // its own; the flattened pool follows CHICKEN_VARIANT_ORDER.
    const CHICKEN_NORMAL_TEX: &[&[ResourceId]] = &[
        &[
            resource_id!("minecraft:textures/entity/chicken/chicken_temperate.png"),
            resource_id!("minecraft:textures/entity/chicken.png"),
        ],
        &[resource_id!(
            "minecraft:textures/entity/chicken/chicken_warm.png"
        )],
    ];
    const CHICKEN_COLD_TEX: &[&[ResourceId]] = &[&[resource_id!(
        "minecraft:textures/entity/chicken/chicken_cold.png"
    )]];
    const CHICKEN_BABY_TEX: &[&[ResourceId]] = &[
        &[resource_id!(
            "minecraft:textures/entity/chicken/chicken_temperate_baby.png"
        )],
        &[resource_id!(
            "minecraft:textures/entity/chicken/chicken_warm_baby.png"
        )],
        &[resource_id!(
            "minecraft:textures/entity/chicken/chicken_cold_baby.png"
        )],
    ];
    const SHEEP_ADULT_TEX: &[&[ResourceId]] = tex_table!("sheep" => "sheep");
    const SHEEP_BABY_TEX: &[&[ResourceId]] = tex_table!("sheep" => "sheep_baby");
    const SHEEP_WOOL_UNDERCOAT_TEX: &[&[ResourceId]] =
        tex_table!("sheep" => "sheep_wool_undercoat");
    const SHEEP_WOOL_TEX: &[&[ResourceId]] = tex_table!("sheep" => "sheep_wool");
    const SHEEP_BABY_WOOL_TEX: &[&[ResourceId]] = tex_table!("sheep" => "sheep_wool_baby");
    const ZOMBIE_TEX: &[&[ResourceId]] = tex_table!("zombie" => "zombie");
    const ZOMBIE_BABY_TEX: &[&[ResourceId]] = tex_table!("zombie" => "zombie_baby");
    const HUSK_TEX: &[&[ResourceId]] = tex_table!("zombie" => "husk");
    const HUSK_BABY_TEX: &[&[ResourceId]] = tex_table!("zombie" => "husk_baby");
    const DROWNED_TEX: &[&[ResourceId]] = tex_table!("zombie" => "drowned");
    const DROWNED_BABY_TEX: &[&[ResourceId]] = tex_table!("zombie" => "drowned_baby");
    const DROWNED_OUTER_TEX: &[&[ResourceId]] = tex_table!("zombie" => "drowned_outer_layer");
    const DROWNED_OUTER_BABY_TEX: &[&[ResourceId]] =
        tex_table!("zombie" => "drowned_outer_layer_baby");
    const ZOMBIE_VILLAGER_TEX: &[&[ResourceId]] =
        tex_table!("zombie_villager" => "zombie_villager");
    const ZOMBIE_VILLAGER_BABY_TEX: &[&[ResourceId]] =
        tex_table!("zombie_villager" => "zombie_villager_baby");
    const ZOMBIE_VILLAGER_TYPE_TEX: &[&[ResourceId]] = villager_type_table!("zombie_villager/type");
    const ZOMBIE_VILLAGER_BABY_TYPE_TEX: &[&[ResourceId]] =
        villager_type_table!("zombie_villager/baby");
    const ZOMBIE_VILLAGER_PROFESSION_TEX: &[&[ResourceId]] =
        villager_profession_table!("zombie_villager/profession");
    const ZOMBIE_VILLAGER_LEVEL_TEX: &[&[ResourceId]] =
        villager_level_table!("zombie_villager/profession_level");
    // Wolf pool: variant_index = variant * 3 + state (0 wild, 1 tame,
    // 2 angry); variants follow WOLF_VARIANT_ORDER.
    const WOLF_TEX: &[&[ResourceId]] = tex_table!("wolf" =>
        "wolf", "wolf_tame", "wolf_angry",
        "wolf_spotted", "wolf_spotted_tame", "wolf_spotted_angry",
        "wolf_snowy", "wolf_snowy_tame", "wolf_snowy_angry",
        "wolf_black", "wolf_black_tame", "wolf_black_angry",
        "wolf_ashen", "wolf_ashen_tame", "wolf_ashen_angry",
        "wolf_rusty", "wolf_rusty_tame", "wolf_rusty_angry",
        "wolf_woods", "wolf_woods_tame", "wolf_woods_angry",
        "wolf_chestnut", "wolf_chestnut_tame", "wolf_chestnut_angry",
        "wolf_striped", "wolf_striped_tame", "wolf_striped_angry");
    const WOLF_BABY_TEX: &[&[ResourceId]] = tex_table!("wolf" =>
        "wolf_baby", "wolf_tame_baby", "wolf_angry_baby",
        "wolf_spotted_baby", "wolf_spotted_tame_baby", "wolf_spotted_angry_baby",
        "wolf_snowy_baby", "wolf_snowy_tame_baby", "wolf_snowy_angry_baby",
        "wolf_black_baby", "wolf_black_tame_baby", "wolf_black_angry_baby",
        "wolf_ashen_baby", "wolf_ashen_tame_baby", "wolf_ashen_angry_baby",
        "wolf_rusty_baby", "wolf_rusty_tame_baby", "wolf_rusty_angry_baby",
        "wolf_woods_baby", "wolf_woods_tame_baby", "wolf_woods_angry_baby",
        "wolf_chestnut_baby", "wolf_chestnut_tame_baby", "wolf_chestnut_angry_baby",
        "wolf_striped_baby", "wolf_striped_tame_baby", "wolf_striped_angry_baby");
    const WOLF_COLLAR_TEX: &[&[ResourceId]] = tex_table!("wolf" => "wolf_collar");
    const WOLF_COLLAR_BABY_TEX: &[&[ResourceId]] = tex_table!("wolf" => "wolf_collar_baby");
    // Cat pool follows CAT_VARIANT_ORDER.
    const CAT_TEX: &[&[ResourceId]] = tex_table!("cat" =>
        "cat_all_black", "cat_black", "cat_british_shorthair", "cat_calico", "cat_jellie",
        "cat_persian", "cat_ragdoll", "cat_red", "cat_siamese", "cat_tabby", "cat_white");
    const CAT_BABY_TEX: &[&[ResourceId]] = tex_table!("cat" =>
        "cat_all_black_baby", "cat_black_baby", "cat_british_shorthair_baby", "cat_calico_baby",
        "cat_jellie_baby", "cat_persian_baby", "cat_ragdoll_baby", "cat_red_baby",
        "cat_siamese_baby", "cat_tabby_baby", "cat_white_baby");
    const CAT_COLLAR_TEX: &[&[ResourceId]] = tex_table!("cat" => "cat_collar");
    const CAT_COLLAR_BABY_TEX: &[&[ResourceId]] = tex_table!("cat" => "cat_collar_baby");
    const OCELOT_TEX: &[&[ResourceId]] = tex_table!("cat" => "ocelot");
    const OCELOT_BABY_TEX: &[&[ResourceId]] = tex_table!("cat" => "ocelot_baby");
    // Rabbit: variant ids 0-6 in vanilla id order, slot 7 = the "Toast"
    // custom-name override.
    const RABBIT_TEX: &[&[ResourceId]] = tex_table!("rabbit" =>
        "rabbit_brown", "rabbit_white", "rabbit_black", "rabbit_white_splotched",
        "rabbit_gold", "rabbit_salt", "rabbit_caerbannog", "rabbit_toast");
    const RABBIT_BABY_TEX: &[&[ResourceId]] = tex_table!("rabbit" =>
        "rabbit_brown_baby", "rabbit_white_baby", "rabbit_black_baby",
        "rabbit_white_splotched_baby", "rabbit_gold_baby", "rabbit_salt_baby",
        "rabbit_caerbannog_baby", "rabbit_toast_baby");
    // Horse variant_index = color id 0-6; markings overlay variant = id - 1.
    const HORSE_TEX: &[&[ResourceId]] = tex_table!("horse" =>
        "horse_white", "horse_creamy", "horse_chestnut", "horse_brown", "horse_black",
        "horse_gray", "horse_darkbrown");
    const HORSE_BABY_TEX: &[&[ResourceId]] = tex_table!("horse" =>
        "horse_white_baby", "horse_creamy_baby", "horse_chestnut_baby", "horse_brown_baby",
        "horse_black_baby", "horse_gray_baby", "horse_darkbrown_baby");
    const HORSE_MARKINGS_TEX: &[&[ResourceId]] = tex_table!("horse" =>
        "horse_markings_white", "horse_markings_whitefield", "horse_markings_whitedots",
        "horse_markings_blackdots");
    const HORSE_MARKINGS_BABY_TEX: &[&[ResourceId]] = tex_table!("horse" =>
        "horse_markings_white_baby", "horse_markings_whitefield_baby",
        "horse_markings_whitedots_baby", "horse_markings_blackdots_baby");
    const DONKEY_TEX: &[&[ResourceId]] = tex_table!("horse" => "donkey");
    const DONKEY_BABY_TEX: &[&[ResourceId]] = tex_table!("horse" => "donkey_baby");
    const MULE_TEX: &[&[ResourceId]] = tex_table!("horse" => "mule");
    const MULE_BABY_TEX: &[&[ResourceId]] = tex_table!("horse" => "mule_baby");
    // `BoatRenderer` and `RaftRenderer` for each wood, with their chest
    // forms.
    #[rustfmt::skip]
    const BOATS: [(EntityKind, &[&[ResourceId]]); 22] = [
        (EntityKind::OakBoat, tex_table!("boat" => "oak")),
        (EntityKind::SpruceBoat, tex_table!("boat" => "spruce")),
        (EntityKind::BirchBoat, tex_table!("boat" => "birch")),
        (EntityKind::JungleBoat, tex_table!("boat" => "jungle")),
        (EntityKind::AcaciaBoat, tex_table!("boat" => "acacia")),
        (EntityKind::CherryBoat, tex_table!("boat" => "cherry")),
        (EntityKind::DarkOakBoat, tex_table!("boat" => "dark_oak")),
        (EntityKind::MangroveBoat, tex_table!("boat" => "mangrove")),
        (EntityKind::PaleOakBoat, tex_table!("boat" => "pale_oak")),
        (EntityKind::PoplarBoat, tex_table!("boat" => "poplar")),
        (EntityKind::BambooRaft, tex_table!("boat" => "bamboo")),
        (EntityKind::OakChestBoat, tex_table!("chest_boat" => "oak")),
        (EntityKind::SpruceChestBoat, tex_table!("chest_boat" => "spruce")),
        (EntityKind::BirchChestBoat, tex_table!("chest_boat" => "birch")),
        (EntityKind::JungleChestBoat, tex_table!("chest_boat" => "jungle")),
        (EntityKind::AcaciaChestBoat, tex_table!("chest_boat" => "acacia")),
        (EntityKind::CherryChestBoat, tex_table!("chest_boat" => "cherry")),
        (EntityKind::DarkOakChestBoat, tex_table!("chest_boat" => "dark_oak")),
        (EntityKind::MangroveChestBoat, tex_table!("chest_boat" => "mangrove")),
        (EntityKind::PaleOakChestBoat, tex_table!("chest_boat" => "pale_oak")),
        (EntityKind::PoplarChestBoat, tex_table!("chest_boat" => "poplar")),
        (EntityKind::BambooChestRaft, tex_table!("chest_boat" => "bamboo")),
    ];
    const SKELETON_HORSE_TEX: &[&[ResourceId]] = tex_table!("horse" => "horse_skeleton");
    const SKELETON_HORSE_BABY_TEX: &[&[ResourceId]] = tex_table!("horse" => "horse_skeleton_baby");
    const ZOMBIE_HORSE_TEX: &[&[ResourceId]] = tex_table!("horse" => "horse_zombie");
    const ZOMBIE_HORSE_BABY_TEX: &[&[ResourceId]] = tex_table!("horse" => "horse_zombie_baby");
    const SQUID_TEX: &[&[ResourceId]] = tex_table!("squid" => "squid");
    const SQUID_BABY_TEX: &[&[ResourceId]] = tex_table!("squid" => "squid_baby");
    const GLOW_SQUID_TEX: &[&[ResourceId]] = tex_table!("squid" => "glow_squid");
    const GLOW_SQUID_BABY_TEX: &[&[ResourceId]] = tex_table!("squid" => "glow_squid_baby");
    const BAT_TEX: &[&[ResourceId]] = tex_table!("bat" => "bat");
    const SNIFFER_TEX: &[&[ResourceId]] = tex_table!("sniffer" => "sniffer");
    const SNIFFLET_TEX: &[&[ResourceId]] = tex_table!("sniffer" => "snifflet");
    const ALLAY_TEX: &[&[ResourceId]] = tex_table!("allay" => "allay");
    const SNOW_GOLEM_TEX: &[&[ResourceId]] = tex_table!("snow_golem" => "snow_golem");
    const WANDERING_TRADER_TEX: &[&[ResourceId]] =
        tex_table!("wandering_trader" => "wandering_trader");
    // Indexed by `WeatheringCopper.WeatherState`.
    const COPPER_GOLEM_TEX: &[&[ResourceId]] = tex_table!("copper_golem" =>
        "copper_golem", "copper_golem_exposed", "copper_golem_weathered", "copper_golem_oxidized");
    const COPPER_GOLEM_EYES_TEX: &[&[ResourceId]] = tex_table!("copper_golem" =>
        "copper_golem_eyes", "copper_golem_eyes_exposed", "copper_golem_eyes_weathered",
        "copper_golem_eyes_oxidized");
    const SULFUR_CUBE_OUTER_TEX: &[&[ResourceId]] =
        tex_table!("sulfur_cube" => "sulfur_cube_outer");
    const SULFUR_CUBE_OUTER_SMALL_TEX: &[&[ResourceId]] =
        tex_table!("sulfur_cube" => "sulfur_cube_outer_small");
    const SULFUR_CUBE_INNER_TEX: &[&[ResourceId]] =
        tex_table!("sulfur_cube" => "sulfur_cube_inner");
    const SULFUR_CUBE_INNER_SMALL_TEX: &[&[ResourceId]] =
        tex_table!("sulfur_cube" => "sulfur_cube_inner_small");
    const DOLPHIN_TEX: &[&[ResourceId]] = tex_table!("dolphin" => "dolphin");
    // Indexed by `Axolotl.Variant` id.
    const AXOLOTL_TEX: &[&[ResourceId]] = tex_table!("axolotl" =>
        "axolotl_lucy", "axolotl_wild", "axolotl_gold", "axolotl_cyan", "axolotl_blue");
    const AXOLOTL_BABY_TEX: &[&[ResourceId]] = tex_table!("axolotl" =>
        "axolotl_lucy_baby", "axolotl_wild_baby", "axolotl_gold_baby", "axolotl_cyan_baby",
        "axolotl_blue_baby");
    const POLAR_BEAR_TEX: &[&[ResourceId]] = tex_table!("bear" => "polarbear");
    const POLAR_BEAR_BABY_TEX: &[&[ResourceId]] = tex_table!("bear" => "polarbear_baby");
    // Indexed by `variant * 2 + sleeping`.
    const FOX_TEX: &[&[ResourceId]] =
        tex_table!("fox" => "fox", "fox_sleep", "fox_snow", "fox_snow_sleep");
    const FOX_BABY_TEX: &[&[ResourceId]] = tex_table!("fox" =>
        "fox_baby", "fox_sleep_baby", "fox_snow_baby", "fox_snow_sleep_baby");
    // Indexed by `Panda.Gene` id.
    const PANDA_TEX: &[&[ResourceId]] = tex_table!("panda" =>
        "panda", "panda_lazy", "panda_worried", "panda_playful", "panda_brown",
        "panda_weak", "panda_aggressive");
    const PANDA_BABY_TEX: &[&[ResourceId]] = tex_table!("panda" =>
        "panda_baby", "lazy_panda_baby", "worried_panda_baby", "playful_panda_baby",
        "brown_panda_baby", "weak_panda_baby", "aggressive_panda_baby");
    // Indexed by `angry * 2 + nectar`.
    const BEE_TEX: &[&[ResourceId]] =
        tex_table!("bee" => "bee", "bee_nectar", "bee_angry", "bee_angry_nectar");
    const BEE_BABY_TEX: &[&[ResourceId]] = tex_table!("bee" =>
        "bee_baby", "bee_nectar_baby", "bee_angry_baby", "bee_angry_nectar_baby");
    // Indexed by `Parrot.Variant` id.
    const PARROT_TEX: &[&[ResourceId]] = tex_table!("parrot" =>
        "parrot_red_blue", "parrot_blue", "parrot_green", "parrot_yellow_blue", "parrot_grey");
    const DOLPHIN_BABY_TEX: &[&[ResourceId]] = tex_table!("dolphin" => "dolphin_baby");
    const TURTLE_TEX: &[&[ResourceId]] = tex_table!("turtle" => "turtle");
    const TURTLE_BABY_TEX: &[&[ResourceId]] = tex_table!("turtle" => "turtle_baby");
    const ARMADILLO_TEX: &[&[ResourceId]] = tex_table!("armadillo" => "armadillo");
    const BREEZE_TEX: &[&[ResourceId]] = tex_table!("breeze" => "breeze");
    const BREEZE_WIND_TEX: &[&[ResourceId]] = tex_table!("breeze" => "breeze_wind");
    const BREEZE_EYES_TEX: &[&[ResourceId]] = tex_table!("breeze" => "breeze_eyes");
    const CAMEL_TEX: &[&[ResourceId]] = tex_table!("camel" => "camel");
    const CAMEL_BABY_TEX: &[&[ResourceId]] = tex_table!("camel" => "camel_baby");
    const CAMEL_HUSK_TEX: &[&[ResourceId]] = tex_table!("camel" => "camel_husk");
    // `FrogVariants` order: temperate, warm, cold (`FROG_VARIANT_ORDER`).
    const FROG_TEX: &[&[ResourceId]] =
        tex_table!("frog" => "frog_temperate", "frog_warm", "frog_cold");
    const RAVAGER_TEX: &[&[ResourceId]] = tex_table!("illager" => "ravager");
    const VEX_TEX: &[&[ResourceId]] = tex_table!("illager" => "vex");
    const NAUTILUS_TEX: &[&[ResourceId]] = tex_table!("nautilus" => "nautilus");
    const NAUTILUS_BABY_TEX: &[&[ResourceId]] = tex_table!("nautilus" => "nautilus_baby");
    const ZOMBIE_NAUTILUS_TEX: &[&[ResourceId]] = tex_table!("nautilus" => "zombie_nautilus");
    const ZOMBIE_NAUTILUS_CORAL_TEX: &[&[ResourceId]] =
        tex_table!("nautilus" => "zombie_nautilus_coral");
    const FROSTBITE_TEX: &[&[ResourceId]] = tex_table!("zombie" => "frostbite");
    const FROSTBITE_BABY_TEX: &[&[ResourceId]] = tex_table!("zombie" => "frostbite_baby");
    const FROSTBITE_OUTER_TEX: &[&[ResourceId]] = tex_table!("zombie" => "frostbite_outer_layer");
    const ARMADILLO_BABY_TEX: &[&[ResourceId]] = tex_table!("armadillo" => "armadillo_baby");
    const GOAT_TEX: &[&[ResourceId]] = tex_table!("goat" => "goat");
    const GOAT_BABY_TEX: &[&[ResourceId]] = tex_table!("goat" => "goat_baby");
    const HOGLIN_TEX: &[&[ResourceId]] = tex_table!("hoglin" => "hoglin");
    const HOGLIN_BABY_TEX: &[&[ResourceId]] = tex_table!("hoglin" => "hoglin_baby");
    const ZOGLIN_TEX: &[&[ResourceId]] = tex_table!("hoglin" => "zoglin");
    const ZOGLIN_BABY_TEX: &[&[ResourceId]] = tex_table!("hoglin" => "zoglin_baby");
    const PIGLIN_TEX: &[&[ResourceId]] = tex_table!("piglin" => "piglin");
    const PIGLIN_BABY_TEX: &[&[ResourceId]] = tex_table!("piglin" => "piglin_baby");
    const PIGLIN_BRUTE_TEX: &[&[ResourceId]] = tex_table!("piglin" => "piglin_brute");
    const ZOMBIFIED_PIGLIN_TEX: &[&[ResourceId]] = tex_table!("piglin" => "zombified_piglin");
    const ZOMBIFIED_PIGLIN_BABY_TEX: &[&[ResourceId]] =
        tex_table!("piglin" => "zombified_piglin_baby");
    // Indexed by `GhastRenderState.isCharging`.
    const GHAST_TEX: &[&[ResourceId]] = tex_table!("ghast" => "ghast", "ghast_shooting");
    const BLAZE_TEX: &[&[ResourceId]] = tex_table!("blaze" => "blaze");
    const HAPPY_GHAST_TEX: &[&[ResourceId]] = tex_table!("ghast" => "happy_ghast");
    const HAPPY_GHAST_BABY_TEX: &[&[ResourceId]] = tex_table!("ghast" => "happy_ghast_baby");
    const HAPPY_GHAST_ROPES_TEX: &[&[ResourceId]] = tex_table!("ghast" => "happy_ghast_ropes");
    // Indexed by `StriderRenderState.isSuffocating`.
    const STRIDER_TEX: &[&[ResourceId]] = tex_table!("strider" => "strider", "strider_cold");
    const STRIDER_BABY_TEX: &[&[ResourceId]] =
        tex_table!("strider" => "strider_baby", "strider_cold_baby");
    // Indexed by `Llama.Variant` id.
    const LLAMA_TEX: &[&[ResourceId]] =
        tex_table!("llama" => "llama_creamy", "llama_white", "llama_brown", "llama_gray");
    const LLAMA_BABY_TEX: &[&[ResourceId]] = tex_table!("llama" =>
        "llama_creamy_baby", "llama_white_baby", "llama_brown_baby", "llama_gray_baby");
    // Indexed by `MushroomCow.Variant` id.
    const MOOSHROOM_TEX: &[&[ResourceId]] = tex_table!("cow" => "mooshroom_red", "mooshroom_brown");
    const MOOSHROOM_BABY_TEX: &[&[ResourceId]] =
        tex_table!("cow" => "mooshroom_red_baby", "mooshroom_brown_baby");
    const COD_TEX: &[&[ResourceId]] = tex_table!("fish" => "cod");
    const SALMON_TEX: &[&[ResourceId]] = tex_table!("fish" => "salmon");
    const PUFFERFISH_TEX: &[&[ResourceId]] = tex_table!("fish" => "pufferfish");
    const IRON_GOLEM_TEX: &[&[ResourceId]] = tex_table!("iron_golem" => "iron_golem");
    // Indexed by crackiness level minus one (low, medium, high).
    const IRON_GOLEM_CRACKINESS_TEX: &[&[ResourceId]] = tex_table!("iron_golem" =>
        "iron_golem_crackiness_low", "iron_golem_crackiness_medium",
        "iron_golem_crackiness_high");
    const TROPICAL_A_TEX: &[&[ResourceId]] = tex_table!("fish" => "tropical_a");
    const TROPICAL_B_TEX: &[&[ResourceId]] = tex_table!("fish" => "tropical_b");
    const TROPICAL_A_PATTERN_TEX: &[&[ResourceId]] = tex_table!("fish" =>
        "tropical_a_pattern_1", "tropical_a_pattern_2", "tropical_a_pattern_3",
        "tropical_a_pattern_4", "tropical_a_pattern_5", "tropical_a_pattern_6");
    const TROPICAL_B_PATTERN_TEX: &[&[ResourceId]] = tex_table!("fish" =>
        "tropical_b_pattern_1", "tropical_b_pattern_2", "tropical_b_pattern_3",
        "tropical_b_pattern_4", "tropical_b_pattern_5", "tropical_b_pattern_6");
    const SKELETON_TEX: &[&[ResourceId]] = tex_table!("skeleton" => "skeleton");
    const STRAY_TEX: &[&[ResourceId]] = tex_table!("skeleton" => "stray");
    const WITHER_SKELETON_TEX: &[&[ResourceId]] = tex_table!("skeleton" => "wither_skeleton");
    const STRAY_OVERLAY_TEX: &[&[ResourceId]] = tex_table!("skeleton" => "stray_overlay");
    const BOGGED_TEX: &[&[ResourceId]] = tex_table!("skeleton" => "bogged");
    const BOGGED_OVERLAY_TEX: &[&[ResourceId]] = tex_table!("skeleton" => "bogged_overlay");
    const CREEPER_TEX: &[&[ResourceId]] = tex_table!("creeper" => "creeper");
    const CREEPER_ARMOR_TEX: &[&[ResourceId]] = tex_table!("creeper" => "creeper_armor");
    // Indexed by whether the invulnerable texture shows.
    const WITHER_TEX: &[&[ResourceId]] = tex_table!("wither" => "wither", "wither_invulnerable");
    const WITHER_ARMOR_TEX: &[&[ResourceId]] = tex_table!("wither" => "wither_armor");
    const SPIDER_TEX: &[&[ResourceId]] = tex_table!("spider" => "spider");
    const SPIDER_EYES_TEX: &[&[ResourceId]] = tex_table!("spider" => "spider_eyes");
    const CAVE_SPIDER_TEX: &[&[ResourceId]] = tex_table!("spider" => "cave_spider");
    const SILVERFISH_TEX: &[&[ResourceId]] = tex_table!("silverfish" => "silverfish");
    const ENDERMITE_TEX: &[&[ResourceId]] = tex_table!("endermite" => "endermite");
    const TADPOLE_TEX: &[&[ResourceId]] = tex_table!("tadpole" => "tadpole");
    const DRAGON_TEX: &[&[ResourceId]] = tex_table!("enderdragon" => "dragon");
    const DRAGON_EYES_TEX: &[&[ResourceId]] = tex_table!("enderdragon" => "dragon_eyes");
    const ENDERMAN_TEX: &[&[ResourceId]] = tex_table!("enderman" => "enderman");
    const ENDERMAN_EYES_TEX: &[&[ResourceId]] = tex_table!("enderman" => "enderman_eyes");
    const SLIME_TEX: &[&[ResourceId]] = tex_table!("slime" => "slime");
    const MAGMA_CUBE_TEX: &[&[ResourceId]] = tex_table!("slime" => "magmacube");
    const WITCH_TEX: &[&[ResourceId]] = &[&[
        resource_id!("minecraft:textures/entity/witch/witch.png"),
        resource_id!("minecraft:textures/entity/witch.png"),
    ]];
    const VILLAGER_TEX: &[&[ResourceId]] = tex_table!("villager" => "villager");
    const VILLAGER_BABY_TEX: &[&[ResourceId]] = tex_table!("villager" => "villager_baby");
    const VILLAGER_TYPE_TEX: &[&[ResourceId]] = villager_type_table!("villager/type");
    const VILLAGER_BABY_TYPE_TEX: &[&[ResourceId]] = villager_type_table!("villager/baby");
    const VILLAGER_PROFESSION_TEX: &[&[ResourceId]] =
        villager_profession_table!("villager/profession");
    const VILLAGER_LEVEL_TEX: &[&[ResourceId]] = villager_level_table!("villager/profession_level");

    // Base and baby models, plus opaque overlays (sheep wool), are all Opaque.
    fn opaque(
        model: BakedEntityModel,
        tex_variants: &'static [&'static [ResourceId]],
        tex_size: u32,
    ) -> VariantDef {
        VariantDef {
            model,
            tex_variants,
            tex_size,
            overlay_kind: OverlayKind::Opaque,
            invisible_outline: false,
        }
    }
    // Vanilla `entityTranslucent`, as a body or a layer.
    fn translucent(
        model: BakedEntityModel,
        tex_variants: &'static [&'static [ResourceId]],
        tex_size: u32,
    ) -> VariantDef {
        VariantDef {
            overlay_kind: OverlayKind::BodyTranslucent,
            ..opaque(model, tex_variants, tex_size)
        }
    }

    // Vanilla `RenderTypes.eyes`: an `EyesLayer`, or the dragon's eyes.
    fn eyes(
        model: BakedEntityModel,
        tex_variants: &'static [&'static [ResourceId]],
        tex_size: u32,
    ) -> VariantDef {
        VariantDef {
            overlay_kind: OverlayKind::EyesTranslucent,
            ..opaque(model, tex_variants, tex_size)
        }
    }

    // Vanilla `EnergySwirlLayer`: the charged creeper's and the powered
    // wither's armor.
    fn swirl(
        model: BakedEntityModel,
        tex_variants: &'static [&'static [ResourceId]],
    ) -> VariantDef {
        VariantDef {
            overlay_kind: OverlayKind::SwirlAdditive,
            ..opaque(model, tex_variants, 64)
        }
    }

    fn outlined_when_invisible(def: VariantDef) -> VariantDef {
        VariantDef {
            invisible_outline: true,
            ..def
        }
    }

    // Cutout layers over a villager-like base skin (vanilla
    // `VillagerProfessionLayer`, shared by villager and zombie villager):
    // slot 0 = biome type, slot 1 = biome type on the no-hat model (used when
    // the profession texture brings its own hat), slot 2 = profession, slot 3
    // = profession level badge. entity_extras gates slot 0 xor 1 and picks
    // each slot's texture variant. The `bake` parameter takes `no_hat`.
    fn villager_like_overlays(
        bake: fn(bool) -> BakedEntityModel,
        type_tex: &'static [&'static [ResourceId]],
        profession_tex: &'static [&'static [ResourceId]],
        level_tex: &'static [&'static [ResourceId]],
    ) -> Vec<VariantDef> {
        // Slots 0/2/3 share one bake of the hatted model.
        let hatted = bake(false);
        vec![
            opaque(hatted.clone(), type_tex, 64),
            opaque(bake(true), type_tex, 64),
            opaque(hatted.clone(), profession_tex, 64),
            opaque(hatted, level_tex, 64),
        ]
    }

    fn villager_like_baby_overlays(
        bake: fn(bool) -> BakedEntityModel,
        type_tex: &'static [&'static [ResourceId]],
    ) -> Vec<VariantDef> {
        vec![
            opaque(bake(false), type_tex, 64),
            opaque(bake(true), type_tex, 64),
        ]
    }

    // Vanilla `LlamaRenderer`, shared by the trader llama. The variant pool
    // is the four coats chestless, then chested. `LlamaDecorLayer` draws in
    // the equipment pass (`EntityRenderInfo::llama_decor`).
    let llama = |kind| MobDef {
        kind,
        anim: AnimationType::Quadruped,
        adult: vec![
            opaque(entity_model::bake_llama_model(false), LLAMA_TEX, 128),
            opaque(entity_model::bake_llama_model(true), LLAMA_TEX, 128),
        ],
        baby: Some(opaque(
            entity_model::bake_baby_llama_model(),
            LLAMA_BABY_TEX,
            64,
        )),
        adult_overlays: vec![],
        baby_overlays: vec![],
    };

    // Vanilla `PiglinRenderer` and `ZombifiedPiglinRenderer`
    // (`entityTranslucent` models).
    // TODO: `CustomHeadLayer` with `PIGLIN_CUSTOM_HEAD_TRANSFORMS`.
    let piglin = |kind, tex, baby_tex: Option<&'static [&'static [ResourceId]]>| MobDef {
        kind,
        anim: AnimationType::Piglin,
        adult: vec![translucent(entity_model::bake_piglin_model(), tex, 64)],
        baby: baby_tex.map(|tex| translucent(entity_model::bake_baby_piglin_model(), tex, 64)),
        adult_overlays: vec![],
        baby_overlays: vec![],
    };
    // Vanilla `HoglinRenderer` and `ZoglinRenderer` (`AbstractHoglinRenderer`).
    let hoglin = |kind, tex, baby_tex| MobDef {
        kind,
        anim: AnimationType::Hoglin,
        adult: vec![opaque(entity_model::bake_hoglin_model(), tex, 128)],
        baby: Some(opaque(entity_model::bake_baby_hoglin_model(), baby_tex, 64)),
        adult_overlays: vec![],
        baby_overlays: vec![],
    };

    let happy_ghast_ropes = |baby| {
        opaque(
            entity_model::bake_happy_ghast_ropes_model(baby),
            HAPPY_GHAST_ROPES_TEX,
            64,
        )
    };

    let mut defs = vec![
        llama(EntityKind::Llama),
        llama(EntityKind::TraderLlama),
        // Vanilla `MushroomCowRenderer`: the cow meshes.
        // `MushroomCowMushroomLayer`'s mushrooms are a block layer
        // (`EntityRenderer::block_layer_poses`).
        MobDef {
            kind: EntityKind::Mooshroom,
            anim: AnimationType::Quadruped,
            adult: vec![opaque(entity_model::bake_cow_model(), MOOSHROOM_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_cow_model(),
                MOOSHROOM_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Armadillo,
            anim: AnimationType::Armadillo,
            adult: vec![opaque(
                entity_model::bake_armadillo_model(),
                ARMADILLO_TEX,
                64,
            )],
            baby: Some(opaque(
                entity_model::bake_baby_armadillo_model(),
                ARMADILLO_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // Vanilla `BreezeRenderer`: the body, then `BreezeWindLayer` and
        // `BreezeEyesLayer`.
        // TODO: the wind's scrolling texture (`RenderTypes.breezeWind`).
        MobDef {
            kind: EntityKind::Breeze,
            anim: AnimationType::Breeze,
            adult: vec![opaque(entity_model::bake_breeze_model(), BREEZE_TEX, 32)],
            baby: None,
            adult_overlays: vec![
                translucent(entity_model::bake_breeze_wind_model(), BREEZE_WIND_TEX, 128),
                eyes(entity_model::bake_breeze_eyes_model(), BREEZE_EYES_TEX, 32),
            ],
            baby_overlays: vec![],
        },
        // Vanilla `CamelRenderer`.
        MobDef {
            kind: EntityKind::Camel,
            anim: AnimationType::Camel,
            adult: vec![opaque(entity_model::bake_camel_model(), CAMEL_TEX, 128)],
            baby: Some(opaque(
                entity_model::bake_baby_camel_model(),
                CAMEL_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::CamelHusk,
            anim: AnimationType::Camel,
            adult: vec![opaque(
                entity_model::bake_camel_model(),
                CAMEL_HUSK_TEX,
                128,
            )],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // Vanilla `FrogRenderer`; frogs never grow from babies (tadpoles do).
        MobDef {
            kind: EntityKind::Frog,
            anim: AnimationType::Frog,
            adult: vec![opaque(entity_model::bake_frog_model(), FROG_TEX, 48)],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // Vanilla `RavagerRenderer`.
        MobDef {
            kind: EntityKind::Ravager,
            anim: AnimationType::Ravager,
            adult: vec![opaque(entity_model::bake_ravager_model(), RAVAGER_TEX, 128)],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // Vanilla `VexRenderer`.
        // TODO: the charging texture and arm pose, and its full brightness
        // (`getBlockLightLevel` is 15).
        MobDef {
            kind: EntityKind::Vex,
            anim: AnimationType::Vex,
            adult: vec![translucent(entity_model::bake_vex_model(), VEX_TEX, 32)],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // Vanilla `NautilusRenderer`.
        MobDef {
            kind: EntityKind::Nautilus,
            anim: AnimationType::Nautilus,
            adult: vec![opaque(
                entity_model::bake_nautilus_model(),
                NAUTILUS_TEX,
                128,
            )],
            baby: Some(opaque(
                entity_model::bake_baby_nautilus_model(),
                NAUTILUS_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // Vanilla `ZombieNautilusRenderer`: the warm variant swaps in the
        // coral-grown model (`ZOMBIE_NAUTILUS_VARIANT_ORDER`).
        MobDef {
            kind: EntityKind::ZombieNautilus,
            anim: AnimationType::Nautilus,
            adult: vec![
                opaque(
                    entity_model::bake_nautilus_model(),
                    ZOMBIE_NAUTILUS_TEX,
                    128,
                ),
                opaque(
                    entity_model::bake_zombie_nautilus_coral_model(),
                    ZOMBIE_NAUTILUS_CORAL_TEX,
                    128,
                ),
            ],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Goat,
            anim: AnimationType::Goat,
            adult: vec![opaque(entity_model::bake_goat_model(), GOAT_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_goat_model(),
                GOAT_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        hoglin(EntityKind::Hoglin, HOGLIN_TEX, HOGLIN_BABY_TEX),
        hoglin(EntityKind::Zoglin, ZOGLIN_TEX, ZOGLIN_BABY_TEX),
        // Vanilla `BlazeRenderer`.
        MobDef {
            kind: EntityKind::Blaze,
            anim: AnimationType::Blaze,
            adult: vec![opaque(entity_model::bake_blaze_model(), BLAZE_TEX, 64)],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Ghast,
            anim: AnimationType::Ghast,
            adult: vec![opaque(entity_model::bake_ghast_model(), GHAST_TEX, 64)],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // Vanilla `HappyGhastRenderer`. Slot 0 is `RopesLayer`; the harness
        // draws in the equipment pass
        // (`EntityRenderInfo::happy_ghast_harness`).
        MobDef {
            kind: EntityKind::HappyGhast,
            anim: AnimationType::Ghast,
            adult: vec![opaque(
                entity_model::bake_happy_ghast_model(),
                HAPPY_GHAST_TEX,
                64,
            )],
            baby: Some(opaque(
                entity_model::bake_baby_happy_ghast_model(),
                HAPPY_GHAST_BABY_TEX,
                64,
            )),
            adult_overlays: vec![happy_ghast_ropes(false)],
            baby_overlays: vec![happy_ghast_ropes(true)],
        },
        // Vanilla `StriderRenderer`; the saddle draws in the equipment pass
        // (`EntityRenderInfo::saddle`).
        MobDef {
            kind: EntityKind::Strider,
            anim: AnimationType::Strider,
            adult: vec![opaque(entity_model::bake_strider_model(), STRIDER_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_strider_model(),
                STRIDER_BABY_TEX,
                32,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // Vanilla `EnderDragonRenderer`: the body, then its eyes.
        MobDef {
            kind: EntityKind::EnderDragon,
            anim: AnimationType::EnderDragon,
            adult: vec![opaque(
                entity_model::bake_ender_dragon_model(),
                DRAGON_TEX,
                256,
            )],
            baby: None,
            adult_overlays: vec![eyes(
                entity_model::bake_ender_dragon_model(),
                DRAGON_EYES_TEX,
                256,
            )],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Axolotl,
            anim: AnimationType::Axolotl,
            adult: vec![opaque(entity_model::bake_axolotl_model(), AXOLOTL_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_axolotl_model(),
                AXOLOTL_BABY_TEX,
                32,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::PolarBear,
            anim: AnimationType::PolarBear,
            adult: vec![opaque(
                entity_model::bake_polar_bear_model(),
                POLAR_BEAR_TEX,
                128,
            )],
            baby: Some(opaque(
                entity_model::bake_baby_polar_bear_model(),
                POLAR_BEAR_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Fox,
            anim: AnimationType::Fox,
            adult: vec![opaque(entity_model::bake_fox_model(), FOX_TEX, 48)],
            baby: Some(opaque(
                entity_model::bake_baby_fox_model(),
                FOX_BABY_TEX,
                32,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Panda,
            anim: AnimationType::Panda,
            adult: vec![opaque(entity_model::bake_panda_model(), PANDA_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_panda_model(),
                PANDA_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // TODO: `BeeStingerLayer` (stingers stuck in players,
        // `BeeStingerModel`). TODO: `BeeFlyingSoundInstance` /
        // `BeeAggressiveSoundInstance`, the looping buzz
        // `postAddEntitySoundInstance` starts per bee; its volume
        // and pitch follow the bee's speed each tick, which the audio engine
        // can't change on a playing sound yet.
        MobDef {
            kind: EntityKind::Bee,
            anim: AnimationType::Bee,
            adult: vec![opaque(entity_model::bake_bee_model(), BEE_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_bee_model(),
                BEE_BABY_TEX,
                32,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // A `MobRenderer`, not an `AgeableMobRenderer`: babies draw the adult
        // mesh. TODO: `ParrotOnShoulderLayer` (needs the player's
        // `DATA_SHOULDER_PARROT_LEFT`/`RIGHT`).
        MobDef {
            kind: EntityKind::Parrot,
            anim: AnimationType::Parrot,
            adult: vec![opaque(entity_model::bake_parrot_model(), PARROT_TEX, 32)],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // TODO: `DolphinCarryingItemLayer` (the item held in its mouth).
        // TODO: `Dolphin.tick`'s client bubble trail (DOLPHIN particles while
        // fast in water, which needs it in `probes_water`), entity event 38's
        // happy-villager particles when fed, and a stranded dolphin's client
        // hops and turns.
        MobDef {
            kind: EntityKind::Dolphin,
            anim: AnimationType::Dolphin,
            adult: vec![opaque(entity_model::bake_dolphin_model(), DOLPHIN_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_dolphin_model(),
                DOLPHIN_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Turtle,
            anim: AnimationType::Turtle,
            adult: vec![opaque(entity_model::bake_turtle_model(), TURTLE_TEX, 128)],
            // `BabyTurtleModel` draws `entityCutoutCull`: its legs are
            // zero-height planes.
            baby: Some(VariantDef {
                model: entity_model::bake_baby_turtle_model(),
                tex_variants: TURTLE_BABY_TEX,
                tex_size: 16,
                overlay_kind: OverlayKind::OpaqueCulled,
                invisible_outline: false,
            }),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Pig,
            anim: AnimationType::Quadruped,
            adult: vec![opaque(entity_model::bake_pig_model(), PIG_ADULT_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_pig_model(),
                PIG_BABY_TEX,
                32,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Cow,
            anim: AnimationType::Quadruped,
            adult: vec![opaque(entity_model::bake_cow_model(), COW_ADULT_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_cow_model(),
                COW_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Chicken,
            anim: AnimationType::Chicken,
            adult: vec![
                opaque(entity_model::bake_chicken_model(), CHICKEN_NORMAL_TEX, 64),
                opaque(
                    entity_model::bake_cold_chicken_model(),
                    CHICKEN_COLD_TEX,
                    64,
                ),
            ],
            baby: Some(opaque(
                entity_model::bake_baby_chicken_model(),
                CHICKEN_BABY_TEX,
                16,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Sheep,
            anim: AnimationType::Quadruped,
            adult: vec![opaque(
                entity_model::bake_sheep_model(),
                SHEEP_ADULT_TEX,
                64,
            )],
            baby: Some(opaque(
                entity_model::bake_baby_sheep_model(),
                SHEEP_BABY_TEX,
                64,
            )),
            adult_overlays: vec![
                opaque(
                    entity_model::bake_sheep_wool_undercoat_model(),
                    SHEEP_WOOL_UNDERCOAT_TEX,
                    64,
                ),
                outlined_when_invisible(opaque(
                    entity_model::bake_sheep_wool_model(),
                    SHEEP_WOOL_TEX,
                    64,
                )),
            ],
            baby_overlays: vec![outlined_when_invisible(opaque(
                entity_model::bake_baby_sheep_wool_model(),
                SHEEP_BABY_WOOL_TEX,
                64,
            ))],
        },
        MobDef {
            kind: EntityKind::Player,
            anim: AnimationType::Humanoid,
            // `DefaultPlayerSkin`'s skins in its order, slim then wide;
            // picked per player (effective_variant_index).
            adult: vec![
                opaque(
                    entity_model::bake_player_model(true),
                    &default_skin::TEXTURES[..default_skin::SLIM_COUNT],
                    64,
                ),
                opaque(
                    entity_model::bake_player_model(false),
                    &default_skin::TEXTURES[default_skin::SLIM_COUNT..],
                    64,
                ),
            ],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Zombie,
            anim: AnimationType::Zombie,
            adult: vec![opaque(entity_model::bake_zombie_model(), ZOMBIE_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_zombie_model(),
                ZOMBIE_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Husk,
            anim: AnimationType::Zombie,
            adult: vec![opaque(entity_model::bake_husk_model(), HUSK_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_zombie_model(),
                HUSK_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Drowned,
            anim: AnimationType::Zombie,
            adult: vec![opaque(
                entity_model::bake_drowned_model(0.0),
                DROWNED_TEX,
                64,
            )],
            baby: Some(opaque(
                entity_model::bake_baby_zombie_model(),
                DROWNED_BABY_TEX,
                64,
            )),
            adult_overlays: vec![opaque(
                entity_model::bake_drowned_model(0.25),
                DROWNED_OUTER_TEX,
                64,
            )],
            baby_overlays: vec![opaque(
                entity_model::bake_baby_drowned_outer_model(),
                DROWNED_OUTER_BABY_TEX,
                64,
            )],
        },
        // Vanilla `FrostbiteRenderer`: the drowned's arms-and-legs layer, and
        // `FrostbiteOuterLayer`, which babies don't get.
        MobDef {
            kind: EntityKind::Frostbite,
            anim: AnimationType::Zombie,
            adult: vec![opaque(
                entity_model::bake_drowned_model(0.0),
                FROSTBITE_TEX,
                64,
            )],
            baby: Some(opaque(
                entity_model::bake_baby_zombie_model(),
                FROSTBITE_BABY_TEX,
                64,
            )),
            adult_overlays: vec![opaque(
                entity_model::bake_drowned_model(0.25),
                FROSTBITE_OUTER_TEX,
                64,
            )],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::ZombieVillager,
            anim: AnimationType::Zombie,
            adult: vec![opaque(
                entity_model::bake_zombie_villager_model(false),
                ZOMBIE_VILLAGER_TEX,
                64,
            )],
            baby: Some(opaque(
                entity_model::bake_baby_zombie_villager_model(false),
                ZOMBIE_VILLAGER_BABY_TEX,
                64,
            )),
            adult_overlays: villager_like_overlays(
                entity_model::bake_zombie_villager_model,
                ZOMBIE_VILLAGER_TYPE_TEX,
                ZOMBIE_VILLAGER_PROFESSION_TEX,
                ZOMBIE_VILLAGER_LEVEL_TEX,
            ),
            baby_overlays: villager_like_baby_overlays(
                entity_model::bake_baby_zombie_villager_model,
                ZOMBIE_VILLAGER_BABY_TYPE_TEX,
            ),
        },
        piglin(EntityKind::Piglin, PIGLIN_TEX, Some(PIGLIN_BABY_TEX)),
        // `PiglinRenderer.getTextureLocation` picks the brute texture first;
        // brutes are never babies.
        piglin(EntityKind::PiglinBrute, PIGLIN_BRUTE_TEX, None),
        piglin(
            EntityKind::ZombifiedPiglin,
            ZOMBIFIED_PIGLIN_TEX,
            Some(ZOMBIFIED_PIGLIN_BABY_TEX),
        ),
        MobDef {
            kind: EntityKind::Skeleton,
            anim: AnimationType::Skeleton,
            adult: vec![opaque(
                entity_model::bake_skeleton_model(),
                SKELETON_TEX,
                64,
            )],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::WitherSkeleton,
            anim: AnimationType::Skeleton,
            adult: vec![opaque(
                entity_model::bake_wither_skeleton_model(),
                WITHER_SKELETON_TEX,
                64,
            )],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Stray,
            anim: AnimationType::Skeleton,
            adult: vec![opaque(entity_model::bake_skeleton_model(), STRAY_TEX, 64)],
            baby: None,
            adult_overlays: vec![opaque(
                entity_model::bake_skeleton_clothing_model(0.25),
                STRAY_OVERLAY_TEX,
                64,
            )],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Bogged,
            anim: AnimationType::Skeleton,
            // Variant 0 = mushrooms, 1 = sheared (empty mushroom parts).
            // TODO: replace with a per-part visibility mask (vanilla
            // `mushrooms.visible = !isSheared`) instead of a second baked
            // model; would also drop the cubeless overlay padding.
            adult: vec![
                opaque(entity_model::bake_bogged_model(false), BOGGED_TEX, 64),
                opaque(entity_model::bake_bogged_model(true), BOGGED_TEX, 64),
            ],
            baby: None,
            adult_overlays: vec![opaque(
                entity_model::bake_bogged_clothing_model(),
                BOGGED_OVERLAY_TEX,
                64,
            )],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Creeper,
            anim: AnimationType::Quadruped,
            adult: vec![opaque(entity_model::bake_creeper_model(), CREEPER_TEX, 64)],
            baby: None,
            // Slot 0: charged-creeper energy swirl (additive, scrolling), shown
            // only when `powered` (gated via overlay_tints in entity_extras).
            adult_overlays: vec![swirl(entity_model::bake_creeper_model(), CREEPER_ARMOR_TEX)],
            baby_overlays: vec![],
        },
        // Slot 0: `WitherArmorLayer`, shown while powered.
        MobDef {
            kind: EntityKind::Wither,
            anim: AnimationType::Wither,
            adult: vec![opaque(entity_model::bake_wither_model(), WITHER_TEX, 64)],
            baby: None,
            adult_overlays: vec![swirl(
                entity_model::bake_wither_armor_model(),
                WITHER_ARMOR_TEX,
            )],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Villager,
            anim: AnimationType::Villager,
            adult: vec![opaque(
                entity_model::bake_villager_model(false),
                VILLAGER_TEX,
                64,
            )],
            baby: Some(opaque(
                entity_model::bake_baby_villager_model(false),
                VILLAGER_BABY_TEX,
                64,
            )),
            // TODO: CustomHeadLayer (worn head items) and CrossedArmsItemLayer
            // (held item) need a held-item layer first.
            adult_overlays: villager_like_overlays(
                entity_model::bake_villager_model,
                VILLAGER_TYPE_TEX,
                VILLAGER_PROFESSION_TEX,
                VILLAGER_LEVEL_TEX,
            ),
            baby_overlays: villager_like_baby_overlays(
                entity_model::bake_baby_villager_model,
                VILLAGER_BABY_TYPE_TEX,
            ),
        },
        MobDef {
            kind: EntityKind::Spider,
            anim: AnimationType::Spider,
            adult: vec![opaque(entity_model::bake_spider_model(), SPIDER_TEX, 64)],
            baby: None,
            // Slot 0: glowing eyes (translucent, full-bright), always visible.
            adult_overlays: vec![eyes(entity_model::bake_spider_model(), SPIDER_EYES_TEX, 64)],
            baby_overlays: vec![],
        },
        // Vanilla `CaveSpiderRenderer`: the spider's renderer with the
        // 0.7-scaled model, its own texture and the same eyes layer.
        MobDef {
            kind: EntityKind::CaveSpider,
            anim: AnimationType::Spider,
            adult: vec![opaque(
                entity_model::bake_cave_spider_model(),
                CAVE_SPIDER_TEX,
                64,
            )],
            baby: None,
            adult_overlays: vec![eyes(
                entity_model::bake_cave_spider_model(),
                SPIDER_EYES_TEX,
                64,
            )],
            baby_overlays: vec![],
        },
        // Vanilla `SilverfishRenderer`.
        MobDef {
            kind: EntityKind::Silverfish,
            anim: AnimationType::Silverfish,
            adult: vec![opaque(
                entity_model::bake_silverfish_model(),
                SILVERFISH_TEX,
                64,
            )],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // Eternal: vanilla `TadpoleRenderer`, no layers.
        MobDef {
            kind: EntityKind::Tadpole,
            anim: AnimationType::Tadpole,
            adult: vec![opaque(entity_model::bake_tadpole_model(), TADPOLE_TEX, 16)],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // Vanilla `EndermiteRenderer`: no layers.
        MobDef {
            kind: EntityKind::Endermite,
            anim: AnimationType::Endermite,
            adult: vec![opaque(
                entity_model::bake_endermite_model(),
                ENDERMITE_TEX,
                64,
            )],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Enderman,
            anim: AnimationType::Enderman,
            adult: vec![opaque(
                entity_model::bake_enderman_model(),
                ENDERMAN_TEX,
                64,
            )],
            baby: None,
            adult_overlays: vec![eyes(
                entity_model::bake_enderman_model(),
                ENDERMAN_EYES_TEX,
                64,
            )],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Slime,
            anim: AnimationType::Static,
            adult: vec![opaque(
                entity_model::bake_slime_inner_model(),
                SLIME_TEX,
                64,
            )],
            baby: None,
            adult_overlays: vec![VariantDef {
                model: entity_model::bake_slime_outer_model(),
                tex_variants: SLIME_TEX,
                tex_size: 64,
                overlay_kind: OverlayKind::BodyTranslucent,
                invisible_outline: true,
            }],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::MagmaCube,
            anim: AnimationType::MagmaCube,
            adult: vec![opaque(
                entity_model::bake_magma_cube_model(),
                MAGMA_CUBE_TEX,
                64,
            )],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Witch,
            anim: AnimationType::Witch,
            adult: vec![opaque(entity_model::bake_witch_model(), WITCH_TEX, 64)],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Wolf,
            anim: AnimationType::Wolf,
            adult: vec![opaque(entity_model::bake_wolf_model(), WOLF_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_wolf_model(),
                WOLF_BABY_TEX,
                32,
            )),
            // Slot 0: dye-tinted collar, tame only.
            adult_overlays: vec![opaque(
                entity_model::bake_wolf_collar_model(),
                WOLF_COLLAR_TEX,
                64,
            )],
            baby_overlays: vec![opaque(
                entity_model::bake_baby_wolf_model(),
                WOLF_COLLAR_BABY_TEX,
                32,
            )],
        },
        MobDef {
            kind: EntityKind::Cat,
            anim: AnimationType::Feline,
            adult: vec![opaque(entity_model::bake_cat_model(), CAT_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_cat_model(),
                CAT_BABY_TEX,
                32,
            )),
            // Slot 0: dye-tinted collar, tame only (its bake is inflated /
            // rescaled per vanilla's collar layers).
            adult_overlays: vec![opaque(
                entity_model::bake_cat_collar_model(),
                CAT_COLLAR_TEX,
                64,
            )],
            baby_overlays: vec![opaque(
                entity_model::bake_baby_cat_collar_model(),
                CAT_COLLAR_BABY_TEX,
                32,
            )],
        },
        MobDef {
            kind: EntityKind::Ocelot,
            anim: AnimationType::Feline,
            adult: vec![opaque(entity_model::bake_ocelot_model(), OCELOT_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_ocelot_model(),
                OCELOT_BABY_TEX,
                32,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Rabbit,
            anim: AnimationType::Rabbit,
            adult: vec![opaque(entity_model::bake_rabbit_model(), RABBIT_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_rabbit_model(),
                RABBIT_BABY_TEX,
                32,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // Saddle and horse armour: `ArmorMeshes::saddle_for` /
        // `body_armor_for`.
        MobDef {
            kind: EntityKind::Horse,
            anim: AnimationType::Equine,
            adult: vec![opaque(entity_model::bake_horse_model(), HORSE_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_horse_model(),
                HORSE_BABY_TEX,
                64,
            )),
            // Slot 0: markings (vanilla `entityTranslucent`), gated on
            // markings != NONE.
            adult_overlays: vec![VariantDef {
                model: entity_model::bake_horse_model(),
                tex_variants: HORSE_MARKINGS_TEX,
                tex_size: 64,
                overlay_kind: OverlayKind::BodyTranslucent,
                invisible_outline: false,
            }],
            baby_overlays: vec![VariantDef {
                model: entity_model::bake_baby_horse_model(),
                tex_variants: HORSE_MARKINGS_BABY_TEX,
                tex_size: 64,
                overlay_kind: OverlayKind::BodyTranslucent,
                invisible_outline: false,
            }],
        },
        MobDef {
            kind: EntityKind::Donkey,
            anim: AnimationType::Equine,
            // Variant 0 = no chest, 1 = chest; the single baby bake absorbs
            // both through `base_variant`'s pool clamp.
            adult: vec![
                opaque(entity_model::bake_donkey_model(0.87, false), DONKEY_TEX, 64),
                opaque(entity_model::bake_donkey_model(0.87, true), DONKEY_TEX, 64),
            ],
            baby: Some(opaque(
                entity_model::bake_baby_donkey_model(),
                DONKEY_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Mule,
            anim: AnimationType::Equine,
            adult: vec![
                opaque(entity_model::bake_donkey_model(0.92, false), MULE_TEX, 64),
                opaque(entity_model::bake_donkey_model(0.92, true), MULE_TEX, 64),
            ],
            baby: Some(opaque(
                entity_model::bake_baby_donkey_model(),
                MULE_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::SkeletonHorse,
            anim: AnimationType::Equine,
            adult: vec![opaque(
                entity_model::bake_undead_horse_model(),
                SKELETON_HORSE_TEX,
                64,
            )],
            baby: Some(opaque(
                entity_model::bake_baby_horse_model(),
                SKELETON_HORSE_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::ZombieHorse,
            anim: AnimationType::Equine,
            adult: vec![opaque(
                entity_model::bake_undead_horse_model(),
                ZOMBIE_HORSE_TEX,
                64,
            )],
            baby: Some(opaque(
                entity_model::bake_baby_horse_model(),
                ZOMBIE_HORSE_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Squid,
            anim: AnimationType::Squid,
            adult: vec![opaque(entity_model::bake_squid_model(), SQUID_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_squid_model(),
                SQUID_BABY_TEX,
                32,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // The glow itself is free (the entity pipeline is unlit/fullbright);
        // the post-hurt dimming rides base_tint.
        MobDef {
            kind: EntityKind::GlowSquid,
            anim: AnimationType::Squid,
            adult: vec![opaque(entity_model::bake_squid_model(), GLOW_SQUID_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_squid_model(),
                GLOW_SQUID_BABY_TEX,
                32,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Bat,
            anim: AnimationType::Bat,
            // Backface-culled: the bat's zero-depth quads are coplanar
            // front/back pairs (vanilla `entityCutoutCull`).
            adult: vec![VariantDef {
                model: entity_model::bake_bat_model(),
                tex_variants: BAT_TEX,
                tex_size: 32,
                overlay_kind: OverlayKind::OpaqueCulled,
                invisible_outline: false,
            }],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Sniffer,
            anim: AnimationType::Sniffer,
            adult: vec![opaque(entity_model::bake_sniffer_model(), SNIFFER_TEX, 192)],
            baby: Some(opaque(
                entity_model::bake_snifflet_model(),
                SNIFFLET_TEX,
                128,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // TODO: `ItemInHandLayer` (the held item) needs a held-item layer.
        MobDef {
            kind: EntityKind::Allay,
            anim: AnimationType::Allay,
            adult: vec![translucent(entity_model::bake_allay_model(), ALLAY_TEX, 32)],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // `SnowGolemHeadLayer`'s pumpkin is a block layer
        // (`EntityRenderer::block_layer_poses`).
        MobDef {
            kind: EntityKind::SnowGolem,
            anim: AnimationType::SnowGolem,
            adult: vec![opaque(
                entity_model::bake_snow_golem_model(),
                SNOW_GOLEM_TEX,
                64,
            )],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // Variant = weathering state. TODO: `ItemInHandLayer`,
        // `BlockDecorationLayer` (the antenna block) and `CustomHeadLayer`
        // need held-item and block-model layers.
        MobDef {
            kind: EntityKind::CopperGolem,
            anim: AnimationType::CopperGolem,
            adult: vec![opaque(
                entity_model::bake_copper_golem_model(),
                COPPER_GOLEM_TEX,
                64,
            )],
            baby: None,
            // Slot 0: the glowing eyes, same variant as the body.
            adult_overlays: vec![eyes(
                entity_model::bake_copper_golem_model(),
                COPPER_GOLEM_EYES_TEX,
                64,
            )],
            baby_overlays: vec![],
        },
        // TODO: `CustomHeadLayer` and `CrossedArmsItemLayer` need a
        // held-item layer, as on the villager.
        MobDef {
            kind: EntityKind::WanderingTrader,
            anim: AnimationType::Villager,
            adult: vec![opaque(
                entity_model::bake_villager_model(false),
                WANDERING_TRADER_TEX,
                64,
            )],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // Slot 0: the inner cube, drawn before the shell. TODO: a contained
        // block replaces the inner cube, which needs block models rendered
        // inside an entity pose; a worn skull needs `CustomHeadLayer`; the lit
        // fuse's white flash needs an overlay flash.
        MobDef {
            kind: EntityKind::SulfurCube,
            anim: AnimationType::Static,
            adult: vec![translucent(
                entity_model::bake_sulfur_cube_model(false, false),
                SULFUR_CUBE_OUTER_TEX,
                128,
            )],
            baby: Some(translucent(
                entity_model::bake_sulfur_cube_model(true, false),
                SULFUR_CUBE_OUTER_SMALL_TEX,
                64,
            )),
            adult_overlays: vec![translucent(
                entity_model::bake_sulfur_cube_model(false, true),
                SULFUR_CUBE_INNER_TEX,
                128,
            )],
            baby_overlays: vec![translucent(
                entity_model::bake_sulfur_cube_model(true, true),
                SULFUR_CUBE_INNER_SMALL_TEX,
                64,
            )],
        },
        MobDef {
            kind: EntityKind::Cod,
            anim: AnimationType::Fish,
            adult: vec![opaque(entity_model::bake_cod_model(), COD_TEX, 32)],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // Variant = size (small/medium/large), three root-scaled bakes.
        MobDef {
            kind: EntityKind::Salmon,
            anim: AnimationType::Fish,
            adult: vec![
                opaque(entity_model::bake_salmon_model(0.5), SALMON_TEX, 32),
                opaque(entity_model::bake_salmon_model(1.0), SALMON_TEX, 32),
                opaque(entity_model::bake_salmon_model(1.5), SALMON_TEX, 32),
            ],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // Variant = shape; the dye-tinted pattern layer picks the matching
        // shape slot (0 small / 1 large, xor-gated in entity_extras).
        MobDef {
            kind: EntityKind::TropicalFish,
            anim: AnimationType::Fish,
            adult: vec![
                opaque(
                    entity_model::bake_tropical_fish_model(false, 0.0),
                    TROPICAL_A_TEX,
                    32,
                ),
                opaque(
                    entity_model::bake_tropical_fish_model(true, 0.0),
                    TROPICAL_B_TEX,
                    32,
                ),
            ],
            baby: None,
            adult_overlays: vec![
                opaque(
                    entity_model::bake_tropical_fish_model(false, 0.008),
                    TROPICAL_A_PATTERN_TEX,
                    32,
                ),
                opaque(
                    entity_model::bake_tropical_fish_model(true, 0.008),
                    TROPICAL_B_PATTERN_TEX,
                    32,
                ),
            ],
            baby_overlays: vec![],
        },
        // Variant = puff state (three meshes).
        MobDef {
            kind: EntityKind::Pufferfish,
            anim: AnimationType::Fish,
            adult: vec![
                opaque(entity_model::bake_pufferfish_model(0), PUFFERFISH_TEX, 32),
                opaque(entity_model::bake_pufferfish_model(1), PUFFERFISH_TEX, 32),
                opaque(entity_model::bake_pufferfish_model(2), PUFFERFISH_TEX, 32),
            ],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // `IronGolemFlowerLayer`'s poppy is a block layer
        // (`EntityRenderer::block_layer_poses`).
        MobDef {
            kind: EntityKind::IronGolem,
            anim: AnimationType::Golem,
            adult: vec![opaque(
                entity_model::bake_iron_golem_model(),
                IRON_GOLEM_TEX,
                128,
            )],
            baby: None,
            // Slot 0: crack overlay, gated on health in entity_extras.
            adult_overlays: vec![opaque(
                entity_model::bake_iron_golem_model(),
                IRON_GOLEM_CRACKINESS_TEX,
                128,
            )],
            baby_overlays: vec![],
        },
    ];
    // Each falls back to its name on 1.21.11 and older.
    const ARROW_TEX: &[&[ResourceId]] = &[
        &[resource_id!(
            "minecraft:textures/entity/projectiles/arrow.png"
        )],
        &[
            resource_id!("minecraft:textures/entity/projectiles/arrow_tipped.png"),
            resource_id!("minecraft:textures/entity/projectiles/tipped_arrow.png"),
        ],
    ];
    const SPECTRAL_ARROW_TEX: &[&[ResourceId]] = &[&[
        resource_id!("minecraft:textures/entity/projectiles/arrow_spectral.png"),
        resource_id!("minecraft:textures/entity/projectiles/spectral_arrow.png"),
    ]];
    const END_CRYSTAL_TEX: &[&[ResourceId]] = tex_table!("end_crystal" => "end_crystal");
    const MINECART_TEX: &[&[ResourceId]] = tex_table!("minecart" => "minecart");
    const SHULKER_BULLET_TEX: &[&[ResourceId]] = tex_table!("shulker" => "spark");
    // `CushionRenderer.TEXTURES_BY_COLOR`, in `DyeColor` id order.
    const CUSHION_TEX: &[&[ResourceId]] = tex_table!("cushion" => "white_cushion",
        "orange_cushion", "magenta_cushion", "light_blue_cushion", "yellow_cushion",
        "lime_cushion", "pink_cushion", "gray_cushion", "light_gray_cushion", "cyan_cushion",
        "purple_cushion", "blue_cushion", "brown_cushion", "green_cushion", "red_cushion",
        "black_cushion");
    const PILLAGER_TEX: &[&[ResourceId]] = tex_table!("illager" => "pillager");
    const VINDICATOR_TEX: &[&[ResourceId]] = tex_table!("illager" => "vindicator");
    const EVOKER_TEX: &[&[ResourceId]] = tex_table!("illager" => "evoker");
    const ILLUSIONER_TEX: &[&[ResourceId]] = tex_table!("illager" => "illusioner");
    const PHANTOM_TEX: &[&[ResourceId]] = tex_table!("phantom" => "phantom");
    const PHANTOM_EYES_TEX: &[&[ResourceId]] = tex_table!("phantom" => "phantom_eyes");
    const GUARDIAN_TEX: &[&[ResourceId]] = tex_table!("guardian" => "guardian");
    const CREAKING_TEX: &[&[ResourceId]] = tex_table!("creaking" => "creaking");
    const WARDEN_TEX: &[&[ResourceId]] = tex_table!("warden" => "warden");
    const WARDEN_BIOLUMINESCENT_TEX: &[&[ResourceId]] =
        tex_table!("warden" => "warden_bioluminescent_layer");
    const WARDEN_SPOTS_1_TEX: &[&[ResourceId]] = tex_table!("warden" => "warden_pulsating_spots_1");
    const WARDEN_SPOTS_2_TEX: &[&[ResourceId]] = tex_table!("warden" => "warden_pulsating_spots_2");
    const WARDEN_HEART_TEX: &[&[ResourceId]] = tex_table!("warden" => "warden_heart");
    const CREAKING_EYES_TEX: &[&[ResourceId]] = tex_table!("creaking" => "creaking_eyes");
    const ELDER_GUARDIAN_TEX: &[&[ResourceId]] = tex_table!("guardian" => "guardian_elder");
    const TRIDENT_TEX: &[&[ResourceId]] = &[&[
        resource_id!("minecraft:textures/entity/trident/trident.png"),
        resource_id!("minecraft:textures/entity/trident.png"),
    ]];
    const ARMOR_STAND_TEX: &[&[ResourceId]] = &[&[
        resource_id!("minecraft:textures/entity/armorstand/armorstand.png"),
        resource_id!("minecraft:textures/entity/armorstand/wood.png"),
    ]];
    let single = |kind, anim, adult| MobDef {
        kind,
        anim,
        adult: vec![adult],
        baby: None,
        adult_overlays: vec![],
        baby_overlays: vec![],
    };
    // The `IllagerRenderer`s; only the illusioner shows the hat.
    // TODO: `CustomHeadLayer` (a raid captain's banner).
    let illager = |kind, tex, hat| {
        single(
            kind,
            AnimationType::Illager,
            opaque(entity_model::bake_illager_model(hat), tex, 64),
        )
    };
    defs.extend([
        // `TippableArrowRenderer` (variant 1 tipped) and
        // `SpectralArrowRenderer`.
        single(
            EntityKind::Arrow,
            AnimationType::Arrow,
            opaque(entity_model::bake_arrow_model(), ARROW_TEX, 32),
        ),
        single(
            EntityKind::SpectralArrow,
            AnimationType::Arrow,
            opaque(entity_model::bake_arrow_model(), SPECTRAL_ARROW_TEX, 32),
        ),
        // TODO: a foil trident's `entitySolidGlint` needs an entity glint pass.
        single(
            EntityKind::Trident,
            AnimationType::Static,
            opaque(entity_model::bake_trident_model(), TRIDENT_TEX, 32),
        ),
        illager(EntityKind::Pillager, PILLAGER_TEX, false),
        illager(EntityKind::Vindicator, VINDICATOR_TEX, false),
        illager(EntityKind::Evoker, EVOKER_TEX, false),
        illager(EntityKind::Illusioner, ILLUSIONER_TEX, true),
        // `GiantMobRenderer`.
        // TODO: its `HumanoidArmorLayer` (`GIANT_ARMOR`, the armour meshes
        // scaled by 6).
        single(
            EntityKind::Giant,
            AnimationType::Zombie,
            opaque(entity_model::bake_giant_model(), ZOMBIE_TEX, 64),
        ),
        // `PhantomRenderer` and its `PhantomEyesLayer`.
        MobDef {
            adult_overlays: vec![eyes(
                entity_model::bake_phantom_model(),
                PHANTOM_EYES_TEX,
                64,
            )],
            ..single(
                EntityKind::Phantom,
                AnimationType::Phantom,
                opaque(entity_model::bake_phantom_model(), PHANTOM_TEX, 64),
            )
        },
        // `WardenRenderer` and its five `LivingEntityEmissiveLayer`s, each a
        // mesh of only its own parts, faded by `warden_layer_alphas`.
        // TODO: `entityTranslucentEmissive` writes depth; the eyes pipeline
        // these draw with doesn't.
        MobDef {
            adult_overlays: vec![
                eyes(
                    entity_model::bake_warden_bioluminescent_model(),
                    WARDEN_BIOLUMINESCENT_TEX,
                    128,
                ),
                eyes(
                    entity_model::bake_warden_pulsating_spots_model(),
                    WARDEN_SPOTS_1_TEX,
                    128,
                ),
                eyes(
                    entity_model::bake_warden_pulsating_spots_model(),
                    WARDEN_SPOTS_2_TEX,
                    128,
                ),
                eyes(entity_model::bake_warden_tendrils_model(), WARDEN_TEX, 128),
                eyes(
                    entity_model::bake_warden_heart_model(),
                    WARDEN_HEART_TEX,
                    128,
                ),
            ],
            ..single(
                EntityKind::Warden,
                AnimationType::Warden,
                opaque(entity_model::bake_warden_model(), WARDEN_TEX, 128),
            )
        },
        // `CreakingRenderer` and its `LivingEntityEmissiveLayer` eyes.
        // TODO: the eyes still draw while it's invisible (`alwaysVisible`).
        MobDef {
            adult_overlays: vec![eyes(
                entity_model::bake_creaking_eyes_model(),
                CREAKING_EYES_TEX,
                64,
            )],
            ..single(
                EntityKind::Creaking,
                AnimationType::Creaking,
                opaque(entity_model::bake_creaking_model(), CREAKING_TEX, 64),
            )
        },
        // `GuardianRenderer` and `ElderGuardianRenderer`.
        single(
            EntityKind::Guardian,
            AnimationType::Guardian,
            opaque(entity_model::bake_guardian_model(false), GUARDIAN_TEX, 64),
        ),
        single(
            EntityKind::ElderGuardian,
            AnimationType::Guardian,
            opaque(
                entity_model::bake_guardian_model(true),
                ELDER_GUARDIAN_TEX,
                64,
            ),
        ),
        single(
            EntityKind::Cushion,
            AnimationType::Static,
            opaque(entity_model::bake_cushion_model(), CUSHION_TEX, 64),
        ),
        // `ShulkerBulletRenderer`: the core, and the glow `entityTranslucent`
        // over it.
        MobDef {
            kind: EntityKind::ShulkerBullet,
            anim: AnimationType::Static,
            adult: vec![opaque(
                entity_model::bake_shulker_bullet_model(),
                SHULKER_BULLET_TEX,
                64,
            )],
            baby: None,
            adult_overlays: vec![translucent(
                entity_model::bake_shulker_bullet_glow_model(),
                SHULKER_BULLET_TEX,
                64,
            )],
            baby_overlays: vec![],
        },
        // `EndCrystalRenderer`.
        single(
            EntityKind::EndCrystal,
            AnimationType::EndCrystal,
            opaque(entity_model::bake_end_crystal_model(), END_CRYSTAL_TEX, 64),
        ),
        // A small stand draws the `ARMOR_STAND_SMALL` mesh (`isBaby` is
        // `isSmall`).
        MobDef {
            baby: Some(opaque(
                entity_model::bake_armor_stand_model(true),
                ARMOR_STAND_TEX,
                64,
            )),
            ..single(
                EntityKind::ArmorStand,
                AnimationType::ArmorStand,
                opaque(
                    entity_model::bake_armor_stand_model(false),
                    ARMOR_STAND_TEX,
                    64,
                ),
            )
        },
    ]);
    // `MinecartRenderer` and `TntMinecartRenderer`: one model, baked once; the
    // non-living pass draws the contents.
    let minecart = entity_model::bake_minecart_model();
    defs.extend(MINECART_KINDS.into_iter().map(|kind| {
        single(
            kind,
            AnimationType::Static,
            opaque(minecart.clone(), MINECART_TEX, 64),
        )
    }));
    defs.extend(BOATS.into_iter().map(|(kind, tex)| {
        let (model, water_patch) = entity_model::bake_boat(kind);
        let tex_size = if eternal_models::entity_model::is_chest_boat(kind) {
            128
        } else {
            64
        };
        // Only boats have a water patch (`BoatRenderer.submitTypeAdditions`);
        // drawn into depth alone, it reuses the boat's texture.
        MobDef {
            kind,
            anim: AnimationType::Boat,
            adult: vec![opaque(model, tex, tex_size)],
            baby: None,
            adult_overlays: water_patch
                .map(|patch| VariantDef {
                    overlay_kind: OverlayKind::WaterMask,
                    ..opaque(patch, tex, tex_size)
                })
                .into_iter()
                .collect(),
            baby_overlays: vec![],
        }
    }));
    defs
}
