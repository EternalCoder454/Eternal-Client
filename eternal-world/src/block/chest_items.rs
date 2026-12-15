//! Eternal: the chest items' special renderer (`ChestSpecialRenderer`), read
//! from each item definition. Upstream Pomme baked one chest mesh, keyed
//! `chest`, in the normal texture, so trapped, ender and copper chest items
//! (all of which name a `minecraft:chest` special model in their own
//! texture) had no mesh and drew nothing: in hand, in the hotbar and
//! inventory, dropped, and as a falling block or block display.

use serde_json::Value;

/// `Sheets.CHEST_MAPPER`'s folder.
const CHEST_SHEET_DIR: &str = "entity/chest/";

/// `ChestSpecialRenderer`'s Christmas texture, which the chest and trapped
/// chest definitions select on Dec 24-26.
const CHRISTMAS: &str = "minecraft:christmas";

/// An item whose definition draws with the `minecraft:chest` special model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChestItem {
    /// The special node's `base` model, which gives the display transforms.
    pub base: String,
    /// The chest sheet's atlas key, e.g. `entity/chest/trapped`.
    pub texture: String,
}

/// The chest special model `definition` draws, if any. A definition with
/// several (the `local_time` select of the chest and trapped chest) picks
/// its Christmas case only when `christmas`, as vanilla's select would.
pub fn chest_item(definition: &Value, christmas: bool) -> Option<ChestItem> {
    let mut found = Vec::new();
    collect(definition, &mut found);
    let pick = |want_christmas: bool| {
        found
            .iter()
            .find(|(_, texture)| (texture == CHRISTMAS) == want_christmas)
    };
    let (base, texture) = pick(christmas).or_else(|| pick(!christmas))?;
    Some(ChestItem {
        base: strip_minecraft(base).to_owned(),
        texture: sheet_key(texture),
    })
}

/// Every `special` node with a `minecraft:chest` model under `node`, as its
/// `base` and `texture`.
fn collect(node: &Value, out: &mut Vec<(String, String)>) {
    match node {
        Value::Object(map) => {
            if map.get("type").and_then(Value::as_str).map(strip_minecraft) == Some("special")
                && let Some(model) = map.get("model")
                && model
                    .get("type")
                    .and_then(Value::as_str)
                    .map(strip_minecraft)
                    == Some("chest")
                && let Some(base) = map.get("base").and_then(Value::as_str)
                && let Some(texture) = model.get("texture").and_then(Value::as_str)
            {
                out.push((base.to_owned(), texture.to_owned()));
                return;
            }
            map.values().for_each(|child| collect(child, out));
        }
        Value::Array(items) => items.iter().for_each(|child| collect(child, out)),
        _ => {}
    }
}

fn strip_minecraft(id: &str) -> &str {
    id.strip_prefix("minecraft:").unwrap_or(id)
}

/// `Sheets.CHEST_MAPPER` for a texture id: `minecraft:trapped` is the
/// `entity/chest/trapped` sprite; another namespace keeps its prefix.
fn sheet_key(texture: &str) -> String {
    match texture.split_once(':') {
        None | Some(("minecraft", _)) => format!("{CHEST_SHEET_DIR}{}", strip_minecraft(texture)),
        Some((namespace, path)) => format!("{namespace}:{CHEST_SHEET_DIR}{path}"),
    }
}

/// Vanilla's `local_time` `MM-dd` cases for the Christmas chest: Dec 24-26,
/// local date, decided once when the models bake.
pub fn is_christmas() -> bool {
    let now = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    now.month() == time::Month::December && (24..=26).contains(&now.day())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn special(base: &str, texture: &str) -> Value {
        json!({
            "type": "minecraft:special",
            "base": base,
            "model": {"type": "minecraft:chest", "texture": texture}
        })
    }

    /// 26.4's `items/trapped_chest.json`.
    fn trapped_chest() -> Value {
        json!({"model": {
            "type": "minecraft:select",
            "property": "minecraft:local_time",
            "pattern": "MM-dd",
            "cases": [{
                "when": ["12-24", "12-25", "12-26"],
                "model": special("minecraft:item/trapped_chest", "minecraft:christmas")
            }],
            "fallback": special("minecraft:item/trapped_chest", "minecraft:trapped")
        }})
    }

    #[test]
    fn every_chest_item_takes_its_own_sheet() {
        let cases = [
            ("item/ender_chest", "minecraft:ender", "entity/chest/ender"),
            (
                "item/copper_chest",
                "minecraft:copper",
                "entity/chest/copper",
            ),
            (
                "item/weathered_copper_chest",
                "minecraft:copper_weathered",
                "entity/chest/copper_weathered",
            ),
        ];
        for (base, texture, sheet) in cases {
            let definition = json!({ "model": special(&format!("minecraft:{base}"), texture) });
            assert_eq!(
                chest_item(&definition, false),
                Some(ChestItem {
                    base: base.to_owned(),
                    texture: sheet.to_owned(),
                })
            );
        }
    }

    #[test]
    fn christmas_case_only_at_christmas() {
        let item = |christmas| chest_item(&trapped_chest(), christmas).unwrap().texture;
        assert_eq!(item(false), "entity/chest/trapped");
        assert_eq!(item(true), "entity/chest/christmas");
        // Copper has no Christmas case and keeps its look.
        let copper = json!({"model": special("item/copper_chest", "copper")});
        assert_eq!(
            chest_item(&copper, true).unwrap().texture,
            "entity/chest/copper"
        );
    }

    #[test]
    fn other_specials_and_models_are_not_chests() {
        let shield = json!({"model": {
            "type": "minecraft:special",
            "base": "minecraft:item/shield",
            "model": {"type": "minecraft:shield"}
        }});
        let plain = json!({"model": {"type": "minecraft:model", "model": "minecraft:item/stone"}});
        assert_eq!(chest_item(&shield, false), None);
        assert_eq!(chest_item(&plain, false), None);
    }

    #[test]
    fn pack_namespaced_texture_keeps_its_namespace() {
        let definition = json!({"model": special("item/chest", "mypack:gold")});
        assert_eq!(
            chest_item(&definition, false).unwrap().texture,
            "mypack:entity/chest/gold"
        );
    }
}
