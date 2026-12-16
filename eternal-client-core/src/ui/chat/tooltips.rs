//! Hover tooltips for text, entities and items (vanilla
//! ItemStack.getTooltipLines).

#[allow(unused_imports)]
use super::*;

/// Vanilla `ChatComponent.QUEUE_EXPAND_ID`.
pub(super) const QUEUE_EXPAND_ID: &str = "minecraft:internal/expand_chat_queue";
/// Vanilla `ChatComponent.GO_TO_RESTRICTIONS_SCREEN`.
pub(super) const GO_TO_RESTRICTIONS_SCREEN: &str = "minecraft:internal/go_to_restrictions_screen";

/// `ConfirmLinkScreen.BUTTON_WIDTH`.
pub(super) const CONFIRM_LINK_BUTTON_WIDTH: i32 = 100;

/// Vanilla `GuiGraphicsExtractor.componentHoverEffect`. `width0` measures
/// styled runs in gui units, as for chat wrapping.
#[allow(clippy::too_many_arguments)]
pub fn push_hover_tooltip(
    elements: &mut Vec<MenuElement>,
    hover: &HoverEvent,
    cursor: (f32, f32),
    screen_w: f32,
    screen_h: f32,
    gs: f32,
    advanced_item_tooltips: bool,
    bindings: &KeyBindings,
    width0: &dyn Fn(&[TextSpan]) -> f32,
) {
    let lines = match hover {
        HoverEvent::Text(component) => {
            let max_width = ((screen_w / gs).ceil() / 2.0).floor().max(200.0);
            wrapped_tooltip_lines_with_bindings(component, max_width, width0, bindings)
        }
        // TODO: a `show_item` hover keeps only its JSON shape
        // (`HoverEvent::Item`), so its components lose payload types and Java
        // number text; the dialog's item body passes its raw tag.
        HoverEvent::Item(value) => {
            item_tooltip_lines_with_bindings(value, None, None, advanced_item_tooltips, bindings)
        }
        HoverEvent::Entity(value) if advanced_item_tooltips => {
            entity_tooltip_lines(value, bindings)
        }
        HoverEvent::Entity(_) => Vec::new(),
    };
    if !lines.is_empty() {
        common::push_tooltip_lines(elements, cursor, screen_w, screen_h, gs, lines);
    }
}

/// Vanilla `DrawingFocusedGraphicsAccess.showTooltip`.
pub(super) fn push_tag_tooltip(
    elements: &mut Vec<MenuElement>,
    tag: &ChatMessageTag,
    cursor: (f32, f32),
    screen_w: f32,
    screen_h: f32,
    gs: f32,
    width0: &dyn Fn(&[TextSpan]) -> f32,
) {
    let lines = wrapped_tooltip_lines(&tag.tooltip_component(), TAG_TOOLTIP_MAX_WIDTH, width0);
    common::push_tooltip_lines(elements, cursor, screen_w, screen_h, gs, lines);
}

/// Vanilla `Font.split(component, max_width)` as tooltip lines, `max_width`
/// in gui units.
pub fn wrapped_tooltip_lines(
    component: &Component,
    max_width: f32,
    width0: &dyn Fn(&[TextSpan]) -> f32,
) -> Vec<TooltipLine> {
    wrapped_tooltip_lines_with_bindings(component, max_width, width0, KeyBindings::defaults())
}

pub(super) fn wrapped_tooltip_lines_with_bindings(
    component: &Component,
    max_width: f32,
    width0: &dyn Fn(&[TextSpan]) -> f32,
    bindings: &KeyBindings,
) -> Vec<TooltipLine> {
    let spans = format_component_spans_with_bindings(component, common::WHITE, bindings);
    wrap_spans(&spans, max_width, width0)
        .into_iter()
        .map(|spans| TooltipLine {
            spans,
            right_align: false,
        })
        .collect()
}

pub fn component_tooltip_lines(component: &Component) -> Vec<TooltipLine> {
    component_tooltip_lines_with_bindings(component, KeyBindings::defaults())
}

pub(super) fn component_tooltip_lines_with_bindings(
    component: &Component,
    bindings: &KeyBindings,
) -> Vec<TooltipLine> {
    span_tooltip_lines(format_component_spans_with_bindings(
        component,
        common::WHITE,
        bindings,
    ))
}

/// One tooltip line per `\n`-separated run, unwrapped.
pub(super) fn span_tooltip_lines(spans: Vec<TextSpan>) -> Vec<TooltipLine> {
    let mut lines = vec![TooltipLine {
        spans: Vec::new(),
        right_align: false,
    }];
    for span in spans {
        let mut first = true;
        for part in span.text.split('\n') {
            if !first {
                lines.push(TooltipLine {
                    spans: Vec::new(),
                    right_align: false,
                });
            }
            first = false;
            if !part.is_empty() {
                lines
                    .last_mut()
                    .unwrap()
                    .spans
                    .push(span.with_text(part.to_owned()));
            }
        }
    }
    if lines.last().is_some_and(|line| line.spans.is_empty()) && lines.len() > 1 {
        lines.pop();
    }
    lines
}

pub(super) fn entity_tooltip_lines(
    value: &serde_json::Value,
    bindings: &KeyBindings,
) -> Vec<TooltipLine> {
    let Some(map) = value.as_object() else {
        return vec![TooltipLine::new(value.to_string(), common::WHITE)];
    };
    let mut lines = Vec::new();
    if let Some(name) = map.get("name")
        && let Ok(component) = Component::from_value(name)
    {
        lines.extend(component_tooltip_lines_with_bindings(&component, bindings));
    }

    if let Some(id) = map.get("id").and_then(serde_json::Value::as_str) {
        // `EntityType.getDescription`: `entity.<namespace>.<path>`.
        let (namespace, path) = id.split_once(':').unwrap_or(("minecraft", id));
        let description = Component::translate(
            format!("entity.{namespace}.{}", path.replace('/', ".")),
            Vec::new(),
        );
        lines.extend(component_tooltip_lines_with_bindings(
            &Component::translate(
                "gui.entity_tooltip.type",
                vec![Argument::Component(Box::new(description))],
            ),
            bindings,
        ));
    }
    if let Some(uuid) = map.get("uuid").and_then(parse_uuid_value) {
        lines.push(TooltipLine::new(uuid.to_string(), common::WHITE));
    }
    lines
}

/// The stack's tooltip. `raw_components` is the item's `components` tag where
/// the stack came as NBT, so its components keep the payloads and Java number
/// text the JSON shape loses.
pub fn item_tooltip_lines(
    value: &serde_json::Value,
    raw_components: Option<&NbtCompound>,
    advanced: bool,
) -> Vec<TooltipLine> {
    item_tooltip_lines_with_bindings(
        value,
        raw_components,
        None,
        advanced,
        KeyBindings::defaults(),
    )
}

/// A held stack's tooltip, vanilla `ItemStack.getTooltipLines`: what a
/// container slot and the creative inventory show.
pub fn stack_tooltip_lines(
    data: &pomme_item::ItemStackData,
    registries: &eternal_game::net::registry_holder::RegistryHolder,
    advanced: bool,
) -> Vec<TooltipLine> {
    let mut json = eternal_game::net::item_codec::stack_json(data, registries);
    // `EnchantmentHelper.forEachModifier` reads the enchantments' effects
    // from the session's registry, which the JSON alone doesn't carry.
    let enchantment_modifiers = json
        .get("components")
        .and_then(serde_json::Value::as_object)
        .and_then(|components| component_value(Some(components), "enchantments"))
        .and_then(serde_json::Value::as_object)
        .map(|enchantments| {
            eternal_game::net::item_codec::enchantment_attribute_modifiers(enchantments, registries)
        })
        .unwrap_or_default();
    if !enchantment_modifiers.is_empty()
        && let Some(map) = json.as_object_mut()
    {
        map.insert(
            ENCHANTMENT_MODIFIERS.to_owned(),
            serde_json::Value::Array(enchantment_modifiers),
        );
    }
    item_tooltip_lines_with_bindings(
        &json,
        None,
        Some(data.component_kinds().len()),
        advanced,
        KeyBindings::defaults(),
    )
}

/// Eternal: where `stack_tooltip_lines` puts the modifiers the stack's
/// enchantments add, read after the item's own in each slot group.
const ENCHANTMENT_MODIFIERS: &str = "eternal:enchantment_modifiers";

/// `component_count` is the stack's components including its item's
/// defaults; a hover's JSON carries only the ones it changes.
pub(super) fn item_tooltip_lines_with_bindings(
    value: &serde_json::Value,
    raw_components: Option<&NbtCompound>,
    component_count: Option<usize>,
    advanced: bool,
    bindings: &KeyBindings,
) -> Vec<TooltipLine> {
    let Some(map) = value.as_object() else {
        return vec![TooltipLine::new(value.to_string(), common::WHITE)];
    };
    let id = map
        .get("id")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("minecraft:air");
    let components = map.get("components").and_then(serde_json::Value::as_object);
    let tooltip_display =
        component_value(components, "tooltip_display").and_then(serde_json::Value::as_object);
    if tooltip_display
        .and_then(|display| display.get("hide_tooltip"))
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
    {
        return Vec::new();
    }

    let kind = id.parse::<ItemKind>().ok();
    let enchanted = component_value(components, "enchantments")
        .and_then(serde_json::Value::as_object)
        .is_some_and(|entries| !entries.is_empty());
    let rarity = component_value(components, "rarity")
        .and_then(serde_json::Value::as_str)
        .and_then(item_rarity_from_name)
        .or_else(|| kind.and_then(pomme_item::defaults::component::<Rarity>))
        .unwrap_or(Rarity::Common);
    let rarity = if enchanted {
        match rarity {
            Rarity::Common | Rarity::Uncommon => Rarity::Rare,
            Rarity::Rare => Rarity::Epic,
            Rarity::Epic => Rarity::Epic,
        }
    } else {
        rarity
    };
    let rarity_rgb = item_rarity_rgb(rarity);

    let path = id.split(':').next_back().unwrap_or(id);
    let item_key = format!("item.minecraft.{path}");
    let block_key = format!("block.minecraft.{path}");
    // A `profile` is a bare name, or `{name, id, properties}`.
    let profile = component_value(components, "profile");
    let profile_name = profile.and_then(|profile| {
        profile
            .as_str()
            .or_else(|| profile.get("name").and_then(serde_json::Value::as_str))
    });
    let default_name = eternal_text::lang::translate(&item_key)
        .or_else(|| eternal_text::lang::translate(&block_key))
        .map(str::to_owned)
        .unwrap_or_else(|| eternal_text::lang::title_case_snake(path));
    // `PlayerHeadItem.getName`: the head of the profile's name.
    let default_name = match profile_name {
        Some(name) if path == "player_head" => {
            eternal_text::lang::translate("block.minecraft.player_head.named").map_or_else(
                || format!("{name}'s Head"),
                |text| text.replacen("%s", name, 1),
            )
        }
        _ => default_name,
    };

    let custom_name = item_component(components, raw_components, "custom_name");
    let item_name = item_component(components, raw_components, "item_name");
    let mut lines = if let Some(name) = custom_name.as_ref().or(item_name.as_ref()) {
        // `ItemStack.getStyledHoverName` wraps the name in a parent carrying
        // the rarity color (and italic for a custom name), so the name's own
        // explicit style wins.
        let parent = ResolvedStyle {
            color: Some(rarity_rgb),
            italic: custom_name.is_some(),
            ..ResolvedStyle::default()
        };
        span_tooltip_lines(format_component_spans_with_parent_and_bindings(
            name,
            &parent,
            common::WHITE,
            bindings,
        ))
    } else {
        vec![TooltipLine::new(default_name, common::rgb(rarity_rgb))]
    };

    for component_name in ["enchantments", "stored_enchantments"] {
        if !tooltip_component_visible(tooltip_display, component_name) {
            continue;
        }
        if let Some(entries) =
            component_value(components, component_name).and_then(serde_json::Value::as_object)
        {
            for (enchantment, level) in entries {
                let Some(level) = level.as_i64() else {
                    continue;
                };
                if level <= 0 {
                    continue;
                }
                lines.push(enchantment_tooltip_line(enchantment, level as i32));
            }
        }
    }

    // `ResolvableProfile.Dynamic.addToTooltip`: a profile with a name or an
    // id, not both, and no properties resolves when shown.
    if tooltip_component_visible(tooltip_display, "profile")
        && let Some(profile) = profile
    {
        let has = |field| profile.get(field).is_some();
        let dynamic = profile.is_string()
            || (has("name") != has("id")
                && profile
                    .get("properties")
                    .is_none_or(|properties| properties.as_array().is_some_and(Vec::is_empty)));
        if dynamic {
            lines.push(TooltipLine::new(
                eternal_text::lang::translate("component.profile.dynamic")
                    .unwrap_or("Dynamic")
                    .to_owned(),
                common::rgb(0xAAAAAA),
            ));
        }
    }

    if tooltip_component_visible(tooltip_display, "lore") {
        let lore: Vec<Component> = match raw_component(raw_components, "lore") {
            Some(NbtTag::List(lore)) => list_elements(lore)
                .iter()
                .filter_map(|line| Component::from_nbt_tag(line).ok())
                .collect(),
            _ => component_value(components, "lore")
                .and_then(serde_json::Value::as_array)
                .map(|lore| {
                    lore.iter()
                        .filter_map(|line| Component::from_value(line).ok())
                        .collect()
                })
                .unwrap_or_default(),
        };
        for line in &lore {
            lines.extend(component_tooltip_lines_with_bindings(line, bindings));
        }
    }

    if tooltip_component_visible(tooltip_display, "attribute_modifiers") {
        let defaults;
        let modifiers = match component_value(components, "attribute_modifiers") {
            Some(modifiers) => modifiers,
            None => {
                defaults = kind
                    .and_then(pomme_item::defaults::component::<AttributeModifiers>)
                    .and_then(|modifiers| {
                        pomme_item::components::Component::value(
                            &modifiers,
                            &pomme_item::hash::Unnamed,
                        )
                    })
                    .map(|modifiers| modifiers.to_json())
                    .unwrap_or_default();
                &defaults
            }
        };
        let mut modifiers = modifiers.as_array().cloned().unwrap_or_default();
        if let Some(extra) = map
            .get(ENCHANTMENT_MODIFIERS)
            .and_then(serde_json::Value::as_array)
        {
            modifiers.extend(extra.iter().cloned());
        }
        lines.extend(attribute_tooltip_lines(&modifiers, bindings));
    }

    if tooltip_component_visible(tooltip_display, "unbreakable")
        && component_value(components, "unbreakable").is_some()
    {
        lines.push(TooltipLine::new(
            eternal_text::lang::translate("item.unbreakable")
                .unwrap_or("Unbreakable")
                .to_owned(),
            common::rgb(0x5555ff),
        ));
    }

    if advanced {
        let damage = component_value(components, "damage")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(0) as i32;
        let max_damage = component_value(components, "max_damage")
            .and_then(serde_json::Value::as_i64)
            .map(|value| value as i32)
            .or_else(|| {
                kind.and_then(pomme_item::defaults::component::<MaxDamage>)
                    .map(|value| value.amount)
            })
            .unwrap_or(0);
        if damage > 0 && max_damage > 0 && tooltip_component_visible(tooltip_display, "damage") {
            let remaining = (max_damage - damage).max(0);
            if eternal_text::lang::translate("item.durability").is_some() {
                let component = Component::translate(
                    "item.durability",
                    vec![
                        Argument::Number(remaining.to_string()),
                        Argument::Number(max_damage.to_string()),
                    ],
                );
                lines.extend(component_tooltip_lines_with_bindings(&component, bindings));
            } else {
                lines.push(TooltipLine::new(
                    format!("Durability: {remaining} / {max_damage}"),
                    common::WHITE,
                ));
            }
        }
        lines.push(TooltipLine::new(id.to_owned(), common::rgb(0x555555)));
        let component_count =
            component_count.unwrap_or_else(|| components.map_or(0, serde_json::Map::len));
        if component_count > 0 {
            if eternal_text::lang::translate("item.components").is_some() {
                let component = Component::translate(
                    "item.components",
                    vec![Argument::Number(component_count.to_string())],
                );
                lines.extend(colored_tooltip_lines(&component, 0x555555, bindings));
            } else {
                lines.push(TooltipLine::new(
                    format!("{component_count} component(s)"),
                    common::rgb(0x555555),
                ));
            }
        }
    }

    lines
}

/// `ItemStack.addAttributeTooltips` over an `attribute_modifiers` list, each
/// slot group's modifiers under its header, as the local player reads them
/// (`ItemAttributeModifiers.Display.Default`).
// TODO: the player's own base attack damage and speed, where a server
// changed them.
pub(super) fn attribute_tooltip_lines(
    modifiers: &[serde_json::Value],
    bindings: &KeyBindings,
) -> Vec<TooltipLine> {
    use eternal_core::attribute::AttributeKind;

    let colored = |component: &Component, rgb| colored_tooltip_lines(component, rgb, bindings);
    let path = |value: Option<&serde_json::Value>| {
        let id = value
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        id.split(':').next_back().unwrap_or(id).to_owned()
    };
    let mut lines = Vec::new();
    for group in pomme_item::components::EquipmentSlotGroup::ALL {
        let group = group.name();
        let mut first = true;
        for entry in modifiers {
            if entry
                .get("slot")
                .and_then(serde_json::Value::as_str)
                .map_or("any", |slot| slot)
                != group
            {
                continue;
            }
            // `Display.CODEC`: `{type, value}`, left out for the default.
            let display = entry.get("display");
            let display_type = display
                .and_then(|display| display.get("type"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or("default");
            let override_text = display.and_then(|display| display.get("value"));
            if display_type == "hidden" {
                continue;
            }
            if first {
                lines.push(TooltipLine::new(String::new(), common::WHITE));
                lines.extend(colored(
                    &Component::translate(format!("item.modifiers.{group}"), Vec::new()),
                    0xAAAAAA,
                ));
                first = false;
            }
            if display_type == "override" {
                if let Some(text) =
                    override_text.and_then(|value| Component::from_value(value).ok())
                {
                    lines.extend(component_tooltip_lines_with_bindings(&text, bindings));
                }
                continue;
            }
            let attribute = path(entry.get("type"));
            let modifier_id = path(entry.get("id"));
            let operation = match entry.get("operation").and_then(serde_json::Value::as_str) {
                Some("add_multiplied_base") => 1,
                Some("add_multiplied_total") => 2,
                _ => 0,
            };
            let mut amount = entry
                .get("amount")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0);
            let base = match modifier_id.as_str() {
                "base_attack_damage" => AttributeKind::AttackDamage.player_base_value(),
                "base_attack_speed" => AttributeKind::AttackSpeed.player_base_value(),
                _ => None,
            };
            if let Some(base) = base {
                amount += base;
            }
            let display_amount = if operation != 0 {
                amount * 100.0
            } else if attribute == "knockback_resistance" {
                amount * 10.0
            } else {
                amount
            };
            let name = Argument::Component(Box::new(Component::translate(
                format!("attribute.name.{attribute}"),
                Vec::new(),
            )));
            let line = |kind: &str, value: f64| {
                Component::translate(
                    format!("attribute.modifier.{kind}.{operation}"),
                    vec![Argument::String(modifier_amount(value)), name.clone()],
                )
            };
            // `Attribute.Sentiment.getStyle`: the colours of an increase and
            // a decrease.
            let (increase, decrease) = match attribute.as_str() {
                "burning_time" | "fall_damage_multiplier" => (0xFF5555, 0x5555FF),
                "gravity" | "scale" | "waypoint_transmit_range" | "waypoint_receive_range" => {
                    (0xAAAAAA, 0xAAAAAA)
                }
                _ => (0x5555FF, 0xFF5555),
            };
            if base.is_some() {
                let mut spaced = colored(&line("equals", display_amount), 0x00AA00);
                if let Some(first) = spaced.first_mut().and_then(|line| line.spans.first_mut()) {
                    first.text.insert(0, ' ');
                }
                lines.extend(spaced);
            } else if amount > 0.0 {
                lines.extend(colored(&line("plus", display_amount), increase));
            } else if amount < 0.0 {
                lines.extend(colored(&line("take", -display_amount), decrease));
            }
        }
    }
    lines
}

/// `component`'s lines, all in one colour.
pub(super) fn colored_tooltip_lines(
    component: &Component,
    rgb: u32,
    bindings: &KeyBindings,
) -> Vec<TooltipLine> {
    let mut lines = component_tooltip_lines_with_bindings(component, bindings);
    for span in lines.iter_mut().flat_map(|line| &mut line.spans) {
        span.color = common::rgb(rgb);
    }
    lines
}

/// `ItemAttributeModifiers.ATTRIBUTE_MODIFIER_FORMAT`: at most two decimals,
/// without trailing zeros.
pub(super) fn modifier_amount(value: f64) -> String {
    let text = format!("{value:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".to_owned()
    } else {
        text.to_owned()
    }
}

/// A component of the stack that is itself a text component, read from the
/// raw tag where there is one.
pub(super) fn item_component(
    components: Option<&serde_json::Map<String, serde_json::Value>>,
    raw_components: Option<&NbtCompound>,
    name: &str,
) -> Option<Component> {
    if let Some(tag) = raw_component(raw_components, name) {
        return Component::from_nbt_tag(tag).ok();
    }
    component_value(components, name).and_then(|value| Component::from_value(value).ok())
}

/// A component of the raw `components` tag, under either spelling of its id.
pub(super) fn raw_component<'a>(
    raw_components: Option<&'a NbtCompound>,
    name: &str,
) -> Option<&'a NbtTag> {
    raw_components.and_then(|components| {
        components
            .get(name)
            .or_else(|| components.get(&format!("minecraft:{name}")))
    })
}

pub(super) fn component_value<'a>(
    components: Option<&'a serde_json::Map<String, serde_json::Value>>,
    name: &str,
) -> Option<&'a serde_json::Value> {
    components.and_then(|components| {
        components
            .get(name)
            .or_else(|| components.get(&format!("minecraft:{name}")))
    })
}

pub(super) fn tooltip_component_visible(
    display: Option<&serde_json::Map<String, serde_json::Value>>,
    name: &str,
) -> bool {
    let Some(hidden) = display
        .and_then(|display| display.get("hidden_components"))
        .and_then(serde_json::Value::as_array)
    else {
        return true;
    };
    !hidden.iter().any(|entry| {
        entry
            .as_str()
            .is_some_and(|hidden| hidden == name || hidden == format!("minecraft:{name}"))
    })
}

pub(super) fn item_rarity_from_name(name: &str) -> Option<Rarity> {
    match name.strip_prefix("minecraft:").unwrap_or(name) {
        "common" => Some(Rarity::Common),
        "uncommon" => Some(Rarity::Uncommon),
        "rare" => Some(Rarity::Rare),
        "epic" => Some(Rarity::Epic),
        _ => None,
    }
}

pub(super) fn item_rarity_rgb(rarity: Rarity) -> u32 {
    match rarity {
        Rarity::Common => 0xffffff,
        Rarity::Uncommon => 0xffff55,
        Rarity::Rare => 0x55ffff,
        Rarity::Epic => 0xff55ff,
    }
}

pub(super) fn enchantment_level_fallback(level: i32) -> String {
    match level {
        1 => "I".to_owned(),
        2 => "II".to_owned(),
        3 => "III".to_owned(),
        4 => "IV".to_owned(),
        5 => "V".to_owned(),
        6 => "VI".to_owned(),
        7 => "VII".to_owned(),
        8 => "VIII".to_owned(),
        9 => "IX".to_owned(),
        10 => "X".to_owned(),
        _ => level.to_string(),
    }
}

pub(super) fn enchantment_tooltip_line(id: &str, level: i32) -> TooltipLine {
    let path = id.split(':').next_back().unwrap_or(id);
    let key = format!("enchantment.minecraft.{path}");
    let name = eternal_text::lang::translate(&key)
        .map(str::to_owned)
        .unwrap_or_else(|| eternal_text::lang::title_case_snake(path));
    let curse = matches!(path, "binding_curse" | "vanishing_curse");
    let single_level = matches!(
        path,
        "aqua_affinity"
            | "binding_curse"
            | "channeling"
            | "flame"
            | "infinity"
            | "mending"
            | "multishot"
            | "silk_touch"
            | "vanishing_curse"
    );
    let text = if level == 1 && single_level {
        name
    } else {
        let level_key = format!("enchantment.level.{level}");
        let level_text = eternal_text::lang::translate(&level_key)
            .map(str::to_owned)
            .unwrap_or_else(|| enchantment_level_fallback(level));
        format!("{name} {level_text}")
    };
    TooltipLine::new(
        text,
        if curse {
            common::rgb(0xff5555)
        } else {
            common::rgb(0xaaaaaa)
        },
    )
}
