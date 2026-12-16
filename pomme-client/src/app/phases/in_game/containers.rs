//! Container screens: scroll, bundles, creative slots and clicks sent to the
//! server.

#[allow(unused_imports)]
use super::*;

/// Vanilla `ScrollWheelHandler.onMouseScroll` on one frame's (x, y) scroll,
/// folded to `BundleMouseActions`' wheel: vertical, else negated horizontal.
pub(super) fn scroll_wheel(accumulated: &mut (f32, f32), (x, y): (f32, f32)) -> i32 {
    let step = |acc: &mut f32, delta: f32| {
        // `Math.signum`, which is 0 for 0 (Rust's `signum` isn't).
        if *acc != 0.0 && delta.partial_cmp(&0.0) != (*acc).partial_cmp(&0.0) {
            *acc = 0.0;
        }
        *acc += delta;
        let whole = acc.trunc();
        *acc -= whole;
        whole as i32
    };
    let wheel_x = step(&mut accumulated.0, x);
    let wheel_y = step(&mut accumulated.1, y);
    if wheel_y == 0 { -wheel_x } else { wheel_y }
}

/// Vanilla `BundleMouseActions.toggleSelectedBundleItem`: the stack's
/// selection follows `Mutable.toggleSelectedItem`, and the packet always goes,
/// naming the slot `packet_offset` on from `slot` (see [`bundle_slot_hover`]).
pub(super) fn toggle_bundle_selection(
    game: &mut GameState,
    sender: &eternal_game::net::sender::PacketSender,
    menu: i32,
    slot: u16,
    packet_offset: u16,
    selected: i32,
) {
    let current = game.selected_bundle_item(menu, slot);
    game.bundle_selection =
        (selected >= 0 && selected != current).then_some((menu, slot, selected));
    send_bundle_selection(sender, slot + packet_offset, selected);
}

pub(super) fn is_bundle_slot(game: &GameState, slot: u16) -> bool {
    game.menu_slots()
        .get(usize::from(slot))
        .and_then(pomme_item::ItemStack::as_present)
        .is_some_and(eternal_game::player::bundle::is_bundle)
}

/// `AbstractContainerScreen.mouseScrolled`: a hovered bundle with items to
/// show takes the wheel before the screen does.
pub(super) fn bundle_takes_scroll(game: &GameState) -> bool {
    game.bundle_hovered
        .is_some_and(|(_, slot, _)| shown_bundle_items(game, slot) > 0)
}

/// Vanilla `BundleItem.getNumberOfItemsToShow` for the stack in `slot`.
pub(super) fn shown_bundle_items(game: &GameState, slot: u16) -> usize {
    game.menu_slots()
        .get(usize::from(slot))
        .and_then(pomme_item::ItemStack::as_present)
        .and_then(eternal_game::player::bundle::contents)
        .map_or(0, |contents| {
            eternal_game::player::bundle::shown_count(contents.items.len())
        })
}

/// Vanilla `BundleMouseActions` for the slot under the cursor, after the
/// frame's clicks: leaving a bundle unselects it (`onStopHovering`), the wheel
/// steps through its contents, and its tooltip stands in for the plain one.
/// Returns whether it drew that tooltip. `packet_offset` is what the open
/// screen's own slot numbering adds to `hovered` in the selection packet;
/// `tab_names` adds the creative screen's tab lines to the tooltip; the last
/// argument is the cursor, the screen size and the GUI scale.
#[allow(clippy::too_many_arguments)]
pub(super) fn bundle_slot_hover(
    elements: &mut Vec<MenuElement>,
    game: &mut GameState,
    sender: &eternal_game::net::sender::PacketSender,
    render_assets: &eternal_bake::render_assets::BlockRenderAssets,
    menu_id: i32,
    hovered: Option<u16>,
    packet_offset: u16,
    tab_names: bool,
    scroll: (f32, f32),
    (cursor, sw, sh, gs): ((f32, f32), f32, f32, f32),
) -> bool {
    use eternal_client_core::ui::bundle::{self, NO_SELECTION};
    if let Some((menu, slot, _)) = game.bundle_hovered
        && menu == menu_id
        && Some(slot) != hovered
        && is_bundle_slot(game, slot)
    {
        toggle_bundle_selection(game, sender, menu_id, slot, packet_offset, NO_SELECTION);
    }
    game.bundle_hovered = hovered.map(|slot| (menu_id, slot, is_bundle_slot(game, slot)));

    let Some((_, slot, true)) = game.bundle_hovered else {
        return false;
    };
    let data = game.menu_slots()[usize::from(slot)]
        .as_present()
        .cloned()
        .expect("a bundle slot holds a stack");
    let shown = shown_bundle_items(game, slot);
    // `BundleMouseActions.onMouseScrolled`.
    // TODO: vanilla steps once per wheel event, scaled by
    // `mouseWheelSensitivity`; the input layer sums a frame's events.
    if shown > 0 && scroll != (0.0, 0.0) {
        let current = game.selected_bundle_item(menu_id, slot);
        let wheel = scroll_wheel(&mut game.bundle_scroll, scroll);
        let next = bundle::next_selection(wheel, current, shown);
        if wheel != 0 && next != current {
            toggle_bundle_selection(game, sender, menu_id, slot, packet_offset, next);
        }
    }
    let selected = game.selected_bundle_item(menu_id, slot);
    bundle::push_selected_icon(elements, &data, selected, render_assets);
    let footer = if tab_names {
        game.creative_state.tab_name_lines(&data)
    } else {
        Vec::new()
    };
    bundle::push_tooltip(elements, &data, selected, footer, (cursor, sw, sh, gs));
    true
}

pub(super) fn send_bundle_selection(
    sender: &eternal_game::net::sender::PacketSender,
    slot: u16,
    selected: i32,
) {
    sender.send(GamePacket::BundleItemSelected {
        slot: i32::from(slot),
        index: selected,
    });
}

/// Vanilla `MultiPlayerGameMode.handleCreativeModeItemAdd`: the creative
/// screen sets an inventory slot directly. Returns whether it was sent, which
/// it never is outside creative.
pub(crate) fn set_creative_slot(
    game: &mut GameState,
    connection: &ConnectionHandle,
    slot_num: u16,
    item: pomme_item::ItemStack,
) -> bool {
    if !send_creative_slot(game, connection, slot_num, item.clone()) {
        return false;
    }
    // Optimistic local update; the server echoes via ContainerSetSlot.
    game.player.inventory.set_slot(slot_num as usize, item);
    game.player.inventory.mark_slot_told(slot_num as usize);
    true
}

/// Vanilla `inventoryMenu.broadcastChanges` under the creative screen's
/// listener: every slot that changed since a creative screen was last told of
/// it goes to the server, lowest first.
pub(super) fn broadcast_creative_slots(game: &mut GameState, connection: &ConnectionHandle) {
    for (slot, item) in game.player.inventory.take_changed_slots() {
        send_creative_slot(game, connection, slot, item);
    }
}

/// Vanilla `MultiPlayerGameMode.handleCreativeModeItemDrop`: the creative
/// screen drops a stack into the world through slot -1.
pub(crate) fn drop_creative_item(
    game: &mut GameState,
    connection: &ConnectionHandle,
    item: pomme_item::ItemStack,
) -> bool {
    let sent = send_creative_slot(game, connection, u16::MAX, item);
    if sent {
        game.player.drop_spam.increment();
    }
    sent
}

/// `ServerboundSetCreativeModeSlotPacket` for `slot_num`, only in creative;
/// the slot is a short on the wire, so `u16::MAX` is vanilla's -1.
pub(super) fn send_creative_slot(
    game: &GameState,
    connection: &ConnectionHandle,
    slot_num: u16,
    item: pomme_item::ItemStack,
) -> bool {
    if !eternal_game::player::is_creative(game.player.game_mode) {
        return false;
    }
    connection.packet_tx.send(GamePacket::SetCreativeModeSlot {
        slot: slot_num as i16,
        stack: item.to_wire(),
    });
    true
}

/// Predict each container click locally (instant UI + drag preview), then send
/// the predicted diff as `HashedStack`es so the server suppresses corrections
/// when the prediction is right (vanilla lockstep).
pub(crate) fn send_container_clicks(
    game: &mut GameState,
    connection: &ConnectionHandle,
    audio: &eternal_audio::AudioEngine,
    ops: Vec<eternal_game::player::click::ClickOperation>,
) {
    use eternal_game::player::click::{
        ClickOperation, QuickCraftClick, QuickCraftKind, QuickCraftStatus,
    };
    use eternal_game::player::menu_click;

    let (container_id, state_id) = match &game.open_container {
        Some(c) => (c.id, c.state_id),
        None => (0, game.inventory_state_id),
    };

    let mut drag_kind = QuickCraftKind::Left;
    let mut drag_slots: Vec<u16> = Vec::new();
    for op in &ops {
        // Eternal: so a server answer to this click is counted.
        eternal_game::player::click_sync::note_click(container_id);
        crafter_slot_clicked(game, connection, audio, op);
        // After the toggle, so a re-enabled crafter slot takes the click.
        let kind = game
            .open_container
            .as_ref()
            .map_or(ContainerKind::Player, |c| c.click_kind(&game.recipe_book));
        let drops = menu_click::drops_item(game.menu_slots(), &game.cursor_item, op);
        let before = game.menu_slots().to_vec();
        let carried = match op {
            ClickOperation::QuickCraft(QuickCraftClick {
                kind: qc_kind,
                status,
            }) => match status {
                QuickCraftStatus::Start => {
                    drag_kind = *qc_kind;
                    drag_slots.clear();
                    game.cursor_item.clone()
                }
                QuickCraftStatus::Add { slot } => {
                    drag_slots.push(*slot);
                    game.cursor_item.clone()
                }
                QuickCraftStatus::End => {
                    let (changed, remainder) = menu_click::drag_distribution(
                        kind,
                        game.menu_slots(),
                        &game.cursor_item,
                        &drag_kind,
                        &drag_slots,
                    );
                    for (s, item) in &changed {
                        game.set_menu_slot(*s as usize, item.clone());
                    }
                    game.cursor_item = remainder.clone();
                    remainder
                }
            },
            other => {
                let mut cursor = std::mem::take(&mut game.cursor_item);
                let mut bundle = game.bundle_click(container_id);
                let merchant_take = game.open_container.as_mut().and_then(|c| {
                    let trade = c.merchant.as_mut()?;
                    menu_click::merchant_result_click(trade, &c.slots, &mut cursor, other)
                });
                let changed = merchant_take.unwrap_or_else(|| {
                    menu_click::apply_click(
                        kind,
                        game.menu_slots(),
                        &mut cursor,
                        other,
                        eternal_game::player::is_creative(game.player.game_mode),
                        &mut bundle,
                    )
                });
                game.finish_bundle_click(container_id, bundle, audio);
                game.cursor_item = cursor;
                for (s, item) in &changed {
                    game.set_menu_slot(*s as usize, item.clone());
                }
                game.cursor_item.clone()
            }
        };
        // `MultiPlayerGameMode.handleContainerInput` diffs every slot after
        // the click, so the slots a slot's listeners set (the stonecutter's
        // result) go out too.
        // TODO: the anvil, grindstone and loom results, which their
        // `slotsChanged` sets on the client too, and the cartography table's,
        // which it clears there.
        let changed = menu_click::changed_slots(&before, game.menu_slots());

        // Vanilla runs the click locally, where the drop swings, before
        // sending it.
        // TODO: as for the other drops, only the packet; the arm doesn't move.
        if drops {
            send_use_swing(&connection.packet_tx, InteractionHand::MainHand);
        }
        let hashed = |item| eternal_game::net::item_codec::hashed_stack(item, &game.registries);
        connection
            .packet_tx
            .send(GamePacket::ContainerClick(ContainerClick {
                container_id,
                state_id: state_id as i32,
                slot: op.slot_num().map(|s| s as i16).unwrap_or(-999),
                button: op.button_num() as i8,
                input: op.input(),
                changed_slots: menu_click::in_sent_order(changed)
                    .iter()
                    .map(|(s, item)| (*s as i16, hashed(item)))
                    .collect(),
                carried: hashed(&carried),
            }));
    }
}

/// Vanilla `CrafterScreen.slotClicked`, run before the click itself: a pickup
/// on an empty grid slot enables it when disabled or, with nothing carried,
/// disables it; a number-key swap of a held item into a disabled slot enables
/// it. The new state is set locally and sent, with a click sound.
pub(super) fn crafter_slot_clicked(
    game: &mut GameState,
    connection: &ConnectionHandle,
    audio: &eternal_audio::AudioEngine,
    op: &eternal_game::player::click::ClickOperation,
) {
    use eternal_client_core::ui::crafter::{GRID_SLOTS, slot_disabled};
    use eternal_game::player::click::{ClickOperation, PickupClick};

    let Some(c) = &mut game.open_container else {
        return;
    };
    if c.screen != ContainerScreen::Crafter
        || eternal_game::player::is_spectator(game.player.game_mode)
    {
        return;
    }
    let (slot, enable) = match op {
        ClickOperation::Pickup(
            PickupClick::Left { slot: Some(s) } | PickupClick::Right { slot: Some(s) },
        ) => {
            let s = usize::from(*s);
            if s >= GRID_SLOTS || !c.slots[s].is_empty() {
                return;
            }
            if slot_disabled(&c.data, s) {
                (s, true)
            } else if game.cursor_item.is_empty() {
                (s, false)
            } else {
                return;
            }
        }
        ClickOperation::Swap(swap) => {
            let s = usize::from(swap.source_slot);
            if s >= GRID_SLOTS || !c.slots[s].is_empty() || !slot_disabled(&c.data, s) {
                return;
            }
            // The player inventory is indexed like the player menu.
            let Some(held) = ContainerKind::Player.swap_target_slot(swap.target_slot) else {
                return;
            };
            if game.player.inventory.slot(held.into()).is_empty() {
                return;
            }
            (s, true)
        }
        _ => return,
    };
    // `CrafterMenu.setSlotState`, then `handleSlotStateChanged`.
    c.data[slot] = if enable { 0 } else { 1 };
    connection
        .packet_tx
        .send(GamePacket::ContainerSlotStateChanged {
            slot: slot as i32,
            container_id: c.id,
            new_state: enable,
        });
    // `player.playSound`: a local sound at the player, in the players source.
    audio.play_world_sound(
        &eternal_audio::SoundRef::event("ui.button.click"),
        eternal_audio::CATEGORY_PLAYERS,
        game.player.position,
        0.4,
        if enable { 1.0 } else { 0.75 },
        fastrand::u64(..),
    );
}
