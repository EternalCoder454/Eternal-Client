use super::*;

impl Translation {
    /// What the recipe rewrites need, on a version with recipe displays.
    pub(super) fn recipe_ctx(&self) -> Option<RecipeCtx<'_>> {
        Some(RecipeCtx {
            remaps: self.to_native,
            layout: self.recipe_layout?,
            items: self.item_grammar()?,
        })
    }

    pub(super) fn recipe_translator(&self, id: u32) -> Option<RecipeTranslator> {
        if id == self.recipe_book_add_id {
            Some(translate_recipe_book_add)
        } else if id == self.update_recipes_id {
            Some(translate_update_recipes)
        } else if id == self.place_ghost_recipe_id {
            Some(translate_place_ghost_recipe)
        } else {
            None
        }
    }
}

pub(super) fn translate_recipe_book_add(
    id: u32,
    payload: &[u8],
    ctx: RecipeCtx<'_>,
) -> Option<Vec<u8>> {
    let mut cur = Cursor::new(payload);
    let mut out = Vec::with_capacity(payload.len() + 8);
    wire::write_varint(&mut out, id);

    // An entry needing an ingredient made only of items the native version
    // lacks (a newer wire's) is left out: an empty ingredient doesn't decode.
    let entries = var_u32(&mut cur)?;
    let mut kept = 0;
    let mut book = Vec::new();
    for _ in 0..entries {
        let mut entry = Vec::new();
        let mut craftable = true;
        copy_varint(&mut cur, &mut entry)?; // RecipeDisplayId
        translate_recipe_display(&mut cur, &mut entry, ctx)?;
        copy_varint(&mut cur, &mut entry)?; // OptionalInt wire sentinel
        copy_varint(&mut cur, &mut entry)?; // RecipeBookCategory
        copy_optional(&mut cur, &mut entry, |cur, out| {
            let requirements = copy_varint(cur, out)?;
            for _ in 0..requirements {
                craftable &= translate_item_holder_set(cur, out, ctx.remaps)?;
            }
            Some(())
        })?;
        copy_bytes(&mut cur, &mut entry, 1)?; // entry flags
        if craftable {
            kept += 1;
            book.extend_from_slice(&entry);
        }
    }
    wire::write_varint(&mut out, kept);
    out.extend_from_slice(&book);
    copy_bytes(&mut cur, &mut out, 1)?; // replace
    (cur.position() as usize == payload.len()).then_some(out)
}

/// Normalizes the post-1.21.2 recipe property sets and stonecutter entries.
pub(super) fn translate_update_recipes(
    id: u32,
    payload: &[u8],
    ctx: RecipeCtx<'_>,
) -> Option<Vec<u8>> {
    let mut cur = Cursor::new(payload);
    let mut out = Vec::with_capacity(payload.len() + 8);
    wire::write_varint(&mut out, id);

    // Items the native version lacks (a newer wire's) leave the sets.
    let property_sets = copy_varint(&mut cur, &mut out)?;
    for _ in 0..property_sets {
        copy_utf(&mut cur, &mut out)?;
        let count = var_u32(&mut cur)?;
        let items = native_items(&mut cur, count, ctx.remaps)?;
        wire::write_varint(&mut out, items.len() as u32);
        for item in items {
            wire::write_varint(&mut out, item);
        }
    }

    // A stonecutter recipe no native item can be its input of is left out.
    // One whose result the native version lacks stays, emptied: the menu
    // picks recipes by index among those an input matches, as the server does.
    let stonecutter = var_u32(&mut cur)?;
    let mut kept = 0;
    let mut recipes = Vec::new();
    for _ in 0..stonecutter {
        let mut recipe = Vec::new();
        let input = translate_item_holder_set(&mut cur, &mut recipe, ctx.remaps)?;
        translate_slot_display(&mut cur, &mut recipe, ctx, MAX_SLOT_DISPLAY_DEPTH)?;
        if input {
            kept += 1;
            recipes.extend_from_slice(&recipe);
        }
    }
    wire::write_varint(&mut out, kept);
    out.extend_from_slice(&recipes);
    (cur.position() as usize == payload.len()).then_some(out)
}

pub(super) fn translate_place_ghost_recipe(
    id: u32,
    payload: &[u8],
    ctx: RecipeCtx<'_>,
) -> Option<Vec<u8>> {
    let mut cur = Cursor::new(payload);
    let mut out = Vec::with_capacity(payload.len() + 8);
    wire::write_varint(&mut out, id);
    copy_varint(&mut cur, &mut out)?; // container id
    translate_recipe_display(&mut cur, &mut out, ctx)?;
    (cur.position() as usize == payload.len()).then_some(out)
}

pub(super) fn translate_recipe_display(
    cur: &mut Cursor<&[u8]>,
    out: &mut Vec<u8>,
    ctx: RecipeCtx<'_>,
) -> Option<()> {
    let source = var_u32(cur)?;
    let display = ctx.remaps.remap(ClientRegistry::RecipeDisplay, source)?;
    wire::write_varint(out, display);
    let slots = |cur: &mut Cursor<&[u8]>, out: &mut Vec<u8>, n: usize| {
        (0..n).try_for_each(|_| translate_slot_display(cur, out, ctx, MAX_SLOT_DISPLAY_DEPTH))
    };
    match display {
        0 => {
            // Shapeless: ingredient displays, result, crafting station.
            translate_slot_display_vec(cur, out, ctx, MAX_SLOT_DISPLAY_DEPTH)?;
            slots(cur, out, 2)
        }
        1 => {
            // Shaped: width, height, ingredient displays, result, station.
            copy_varint(cur, out)?;
            copy_varint(cur, out)?;
            translate_slot_display_vec(cur, out, ctx, MAX_SLOT_DISPLAY_DEPTH)?;
            slots(cur, out, 2)
        }
        2 => {
            // Furnace: ingredient, fuel, result, station, duration, xp.
            slots(cur, out, 4)?;
            copy_varint(cur, out)?;
            copy_bytes(cur, out, 4)
        }
        // Stonecutter: input, result, station.
        3 => slots(cur, out, 3),
        // Smithing: template, base, addition, result, station.
        4 => slots(cur, out, 5),
        _ => None,
    }
}

pub(super) fn translate_slot_display_vec(
    cur: &mut Cursor<&[u8]>,
    out: &mut Vec<u8>,
    ctx: RecipeCtx<'_>,
    depth: usize,
) -> Option<()> {
    let len = copy_varint(cur, out)?;
    (0..len).try_for_each(|_| translate_slot_display(cur, out, ctx, depth))
}

/// One slot display, `depth` levels of nesting allowed below it.
pub(super) fn translate_slot_display(
    cur: &mut Cursor<&[u8]>,
    out: &mut Vec<u8>,
    ctx: RecipeCtx<'_>,
    depth: usize,
) -> Option<()> {
    let depth = depth.checked_sub(1)?;
    let nested =
        |cur: &mut Cursor<&[u8]>, out: &mut Vec<u8>| translate_slot_display(cur, out, ctx, depth);
    let source = var_u32(cur)?;
    let display = ctx.remaps.remap(ClientRegistry::SlotDisplay, source)?;
    if display == SMITHING_TRIM_DISPLAY && ctx.layout.trim_pattern_display {
        // No later version names a trim pattern by its template item, so keep
        // the untrimmed base: the nearest display the native version can carry.
        nested(cur, out)?;
        let mut discarded = Vec::new();
        nested(cur, &mut discarded)?; // material
        return nested(cur, &mut discarded); // pattern
    }
    let display_at = out.len();
    wire::write_varint(out, display);
    // An item the native version lacks (a newer wire's) empties the display.
    let empty = |out: &mut Vec<u8>| {
        out.truncate(display_at);
        out.push(0);
        Some(())
    };
    match display {
        0 | 1 => Some(()),     // empty, any_fuel
        2 => nested(cur, out), // with_any_potion
        3 => {
            // only_with_component
            nested(cur, out)?;
            let component = var_u32(cur)?;
            wire::write_varint(
                out,
                ctx.remaps
                    .remap(ClientRegistry::DataComponentType, component)?,
            );
            Some(())
        }
        4 => {
            let item = var_u32(cur)?;
            match ctx.remaps.remap(ClientRegistry::Item, item) {
                Some(item) => wire::write_varint(out, item),
                None => return empty(out),
            }
            Some(())
        }
        5 => {
            let (item, count) = read_item_and_count(cur, ctx.layout.item_stack_count_first)?;
            let mut patch = Vec::new();
            ctx.items.patch(cur, &mut patch)?;
            let Some(item) = ctx.remaps.remap(ClientRegistry::Item, item) else {
                return empty(out);
            };
            wire::write_varint(out, item);
            wire::write_varint(out, count as u32);
            out.extend_from_slice(&patch);
            Some(())
        }
        6 if ctx.layout.tag_holder_set => translate_item_holder_set(cur, out, ctx.remaps).map(drop),
        6 => {
            // tag: 26.3 reads a `HolderSet`, whose named form is a zero
            // ahead of the tag id every older version sent.
            out.push(0);
            copy_utf(cur, out)
        }
        7 | 9 => {
            // dyed (dye, target), with_remainder (input, remainder)
            nested(cur, out)?;
            nested(cur, out)
        }
        SMITHING_TRIM_DISPLAY => {
            nested(cur, out)?;
            nested(cur, out)?;
            translate_trim_pattern_holder(cur, out)
        }
        10 => translate_slot_display_vec(cur, out, ctx, depth),
        _ => None,
    }
}

/// One `Holder<TrimPattern>`: a registry id + 1, or 0 and an inline pattern
/// (asset id, description, decal).
pub(super) fn translate_trim_pattern_holder(
    cur: &mut Cursor<&[u8]>,
    out: &mut Vec<u8>,
) -> Option<()> {
    let holder = var_u32(cur)?;
    wire::write_varint(out, holder);
    if holder != 0 {
        // Registry references use the connection's dynamic trim-pattern
        // registry directly; there is no static client remap to apply.
        return Some(());
    }

    copy_utf(cur, out)?; // asset id
    let description_at = cur.position() as usize;
    Reader::on_cursor(cur, Reader::nbt).ok()?; // description
    out.extend_from_slice(&cur.get_ref()[description_at..cur.position() as usize]);
    copy_bytes(cur, out, 1) // decal
}
