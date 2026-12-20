//! Screens and HUD pieces drawn during the per-frame update: containers,
//! the creative inventory, pause and death menus, the HUD, chat and the
//! chunk-load results.

#[allow(unused_imports)]
use super::*;

/// The player inventory and every container screen (vanilla
/// `AbstractContainerScreen` and its subclasses): drawing, clicks, previews
/// and tooltips, while one is open and no server dialog covers it.
#[allow(clippy::too_many_arguments)]
pub(super) fn container_screens(
    core: &mut AppCore,
    gfx: &mut Gfx,
    connection: &ConnectionHandle,
    game: &mut GameState,
    elements: &mut Vec<MenuElement>,
    (sw, sh, gs): (f32, f32, f32),
    partial_tick: f32,
    text_events: &[eternal_client_core::ui::text_edit::TextInputEvent],
    dialog_open: bool,
    player_preview: &mut Option<eternal_render::renderer::PlayerPreview>,
    book_preview: &mut Option<eternal_render::renderer::BookPreview>,
    entity_preview: &mut Option<eternal_render::renderer::EntityPreview>,
    mount_portrait: &mut Option<([f32; 4], f32, i32)>,
    screen_pointer: &mut bool,
    close_inventory: &mut bool,
) {
    if (game.inventory_open || game.open_container.is_some()) && !dialog_open {
        eternal_gui::mark(
            &*elements,
            if game.open_container.is_some() {
                "screen.container"
            } else {
                "screen.inventory"
            },
        );
        let cursor = core.input.cursor_pos();
        let raw_left = core.input.left_just_pressed();
        let raw_right = core.input.right_just_pressed();
        // Eternal: Mouse Tweaks' options for this frame (`ui/mouse_tweaks.rs`).
        {
            use eternal_client_core::ui::mouse_tweaks;
            let c = &core.menu.controls;
            let on_hypixel = !game.singleplayer
                && crate::app::input::inv_move::is_hypixel(
                    &eternal_net_client::net::connection::last_server(),
                );
            mouse_tweaks::configure(mouse_tweaks::Settings {
                rmb_drag: c.mt_rmb_drag,
                lmb_drag: c.mt_lmb_drag,
                shift_drag: c.mt_shift_drag,
                wheel: c.mt_wheel,
                wheel_direction: mouse_tweaks::WheelDirection::from_index(c.mt_wheel_direction),
                last_first: c.mt_last_first,
                alt_drop: c.mt_alt_drop,
                alt_held: core.input.alt_held(),
                blocked: on_hypixel && !c.mt_hypixel,
            });
        }
        let recipe_context = if game.inventory_open {
            Some((
                eternal_client_core::ui::recipe_book::RecipeBookScreenSpec::player(0),
                game.player.inventory.slots().to_vec(),
            ))
        } else {
            game.open_container
                .as_ref()
                .and_then(|container| match container.screen {
                    ContainerScreen::CraftingTable => Some((
                        eternal_client_core::ui::recipe_book::RecipeBookScreenSpec::crafting_table(
                            container.id,
                        ),
                        container.slots.clone(),
                    )),
                    ContainerScreen::Furnace(variant) => Some((
                        eternal_client_core::ui::recipe_book::RecipeBookScreenSpec::furnace(
                            container.id,
                            variant.recipe_book_type(),
                        ),
                        container.slots.clone(),
                    )),
                    _ => None,
                })
        };
        if recipe_context.is_none() && game.recipe_book_ui.has_screen() {
            game.recipe_book_ui
                .reset_for_closed_screen(&mut game.recipe_book);
        }
        let recipe_selection_key = !game.recipe_book_ui.captures_typing()
            && (core.input.key_just_pressed(winit::keyboard::KeyCode::Space)
                || core.input.key_just_pressed(winit::keyboard::KeyCode::Enter)
                || core
                    .input
                    .key_just_pressed(winit::keyboard::KeyCode::NumpadEnter));
        let recipe_frame = recipe_context.as_ref().map(|(spec, slots)| {
            eternal_client_core::ui::recipe_book::handle_input(
                &mut game.recipe_book_ui,
                &mut game.recipe_book,
                &connection.packet_tx,
                *spec,
                sw,
                sh,
                gs,
                cursor,
                raw_left,
                raw_right,
                core.input.shift_held(),
                recipe_selection_key,
                &text_events,
                slots,
                &|t, s| gfx.renderer.menu_text_width(t, s),
            )
        });
        let book_blocks_pointer = recipe_context
            .as_ref()
            .zip(recipe_frame.as_ref())
            .is_some_and(|((spec, _), frame)| {
                frame.consumed_left_click
                    || frame.consumed_right_click
                    || eternal_client_core::ui::recipe_book::click_hits_book(
                        &game.recipe_book,
                        spec.kind,
                        sw,
                        sh,
                        gs,
                        cursor,
                    )
            });
        // Key shortcuts stay quiet while a text field (anvil rename or recipe
        // search) types.
        let keys_live = !game.wants_text_input();
        let menu_scroll = core.input.consume_menu_scroll_xy();
        let bundle_scrolls = bundle_takes_scroll(game);
        let input = eternal_client_core::ui::container::ContainerInput {
            left_pressed: raw_left && !book_blocks_pointer,
            right_pressed: raw_right && !book_blocks_pointer,
            mouse_pressed: core.input.mouse_just_pressed() && !book_blocks_pointer,
            mouse_released: core.input.mouse_just_released(),
            left_held: core.input.left_held() && !book_blocks_pointer,
            right_held: core.input.right_held() && !book_blocks_pointer,
            middle_held: core.input.action_held(Action::PickBlock) && !book_blocks_pointer,
            creative: eternal_game::player::is_creative(game.player.game_mode),
            cursor_moved: core.input.cursor_moved_this_frame(),
            middle_pressed: core
                .input
                .key_bindings
                .inputs_for_action(Action::PickBlock)
                .any(|key| {
                    (keys_live || !matches!(key, InputKey::Keyboard(_)))
                        && core.input.input_just_pressed(key)
                })
                && !book_blocks_pointer,
            shift: core.input.shift_held(),
            hotbar_swap: keys_live
                .then(|| core.input.hotbar_key_just_pressed())
                .flatten(),
            swap_offhand: keys_live && core.input.action_input_just_pressed(Action::SwapOffhand),
            throw: keys_live && core.input.action_input_just_pressed(Action::DropItem),
            throw_all: core.input.ctrl_held(),
        };
        // Eternal: middle-click sorting/locking should always respond to the
        // physical middle mouse button even if the player rebound or unbound
        // Pick Block, while still honouring the Pick Block bind too.
        let sort_middle_pressed = (input.middle_pressed
            || core
                .input
                .input_just_pressed(&InputKey::Mouse(winit::event::MouseButton::Middle)))
            && !book_blocks_pointer;
        // The anvil rename field consumes this frame's typing; a changed
        // accepted name goes to the server (vanilla `onNameChanged`).
        if let Some(c) = &mut game.open_container
            && let Some(state) = &mut c.anvil
            && let Some(name) =
                eternal_client_core::ui::anvil::update_rename(state, &c.slots, &text_events, &|s| {
                    gfx.renderer.menu_text_width(s, common::FONT_SIZE)
                })
        {
            connection.packet_tx.send(GamePacket::RenameItem { name });
        }
        let main_x_offset = recipe_frame.map_or(0.0, |frame| frame.main_x_offset);
        let (mut effects, effect_tooltip) = game.screen_effects(sw, sh, gs, cursor, &|spans, s| {
            gfx.renderer.menu_spans_width(spans, s)
        });
        let recipe_book_visible = recipe_frame.is_some_and(|frame| frame.visible);
        let hide_main_for_book = recipe_frame.is_some_and(|frame| frame.visible && frame.narrow);
        let mut deferred_recipe_cursor = pomme_item::ItemStack::Empty;
        let (clicked_outside, ops, hovered, pointer) = if hide_main_for_book {
            // `AbstractRecipeBookScreen`: a narrow screen with the book open
            // shows only the screen's background behind it, and the book
            // takes every click.
            let cursor = core.input.cursor_pos();
            match game.open_container.as_ref().map(|c| (c.screen, &c.data)) {
                Some((ContainerScreen::CraftingTable, _)) => {
                    eternal_client_core::ui::crafting_table::push_crafting_table_background(
                        elements, sw, sh, gs, 0.0,
                    );
                }
                Some((ContainerScreen::Furnace(variant), data)) => {
                    eternal_client_core::ui::furnace::push_furnace_background(
                        elements, sw, sh, gs, variant, data, 0.0,
                    );
                }
                _ => {
                    let (_, preview) =
                        eternal_client_core::ui::inventory::push_inventory_background(
                            elements,
                            sw,
                            sh,
                            gs,
                            0.0,
                            cursor,
                            &game.player.inventory,
                        );
                    elements.append(&mut effects);
                    *player_preview = Some(preview);
                }
            }
            (false, Vec::new(), None, false)
        } else if let Some(container) = &mut game.open_container {
            let result = match container.screen {
                ContainerScreen::CraftingTable => {
                    eternal_client_core::ui::crafting_table::build_crafting_table(
                        elements,
                        sw,
                        sh,
                        core.input.cursor_pos(),
                        &input,
                        &container.slots,
                        &container.title,
                        &game.cursor_item,
                        &mut game.inv_drag,
                        &mut game.inv_last_click,
                        gs,
                        main_x_offset,
                        recipe_book_visible.then_some(&mut deferred_recipe_cursor),
                    )
                }
                ContainerScreen::Furnace(variant) => {
                    eternal_client_core::ui::furnace::build_furnace(
                        elements,
                        sw,
                        sh,
                        core.input.cursor_pos(),
                        &input,
                        variant,
                        &container.slots,
                        &container.data,
                        &container.title,
                        &game.cursor_item,
                        &mut game.inv_drag,
                        &mut game.inv_last_click,
                        gs,
                        main_x_offset,
                        recipe_book_visible.then_some(&mut deferred_recipe_cursor),
                        &|t, s| gfx.renderer.menu_text_width(t, s),
                    )
                }
                ContainerScreen::Chest { rows } => eternal_client_core::ui::chest::build_chest(
                    elements,
                    sw,
                    sh,
                    core.input.cursor_pos(),
                    &input,
                    rows,
                    &container.slots,
                    &container.title,
                    &game.cursor_item,
                    &mut game.inv_drag,
                    &mut game.inv_last_click,
                    gs,
                ),
                ContainerScreen::ShulkerBox
                | ContainerScreen::Hopper
                | ContainerScreen::Dispenser => eternal_client_core::ui::chest::build_grid_screen(
                    elements,
                    sw,
                    sh,
                    core.input.cursor_pos(),
                    &input,
                    container.screen.click_kind(),
                    &container.slots,
                    &container.title,
                    &game.cursor_item,
                    &mut game.inv_drag,
                    &mut game.inv_last_click,
                    gs,
                    &|t, s| gfx.renderer.menu_text_width(t, s),
                ),
                ContainerScreen::BrewingStand => {
                    eternal_client_core::ui::brewing_stand::build_brewing_stand(
                        elements,
                        sw,
                        sh,
                        core.input.cursor_pos(),
                        &input,
                        &container.slots,
                        &container.data,
                        // 26.3 added the total fuel and brew time data slots.
                        eternal_core::version::session_protocol() >= 777,
                        container.click_kind(&game.recipe_book),
                        &container.title,
                        &game.cursor_item,
                        &mut game.inv_drag,
                        &mut game.inv_last_click,
                        gs,
                        &|t, s| gfx.renderer.menu_text_width(t, s),
                    )
                }
                ContainerScreen::Crafter => eternal_client_core::ui::crafter::build_crafter(
                    elements,
                    sw,
                    sh,
                    core.input.cursor_pos(),
                    &input,
                    container.click_kind(&game.recipe_book),
                    &container.slots,
                    &container.data,
                    eternal_game::player::is_spectator(game.player.game_mode),
                    &container.title,
                    &game.cursor_item,
                    &mut game.inv_drag,
                    &mut game.inv_last_click,
                    gs,
                    &|t, s| gfx.renderer.menu_text_width(t, s),
                ),
                ContainerScreen::Anvil => eternal_client_core::ui::anvil::build_anvil(
                    elements,
                    sw,
                    sh,
                    core.input.cursor_pos(),
                    &input,
                    &container.slots,
                    &container.data,
                    &container.title,
                    container.anvil.as_ref().expect("anvil screen has state"),
                    game.player.experience_level,
                    eternal_game::player::is_creative(game.player.game_mode),
                    &game.cursor_item,
                    &mut game.inv_drag,
                    &mut game.inv_last_click,
                    gs,
                    &|t, s| gfx.renderer.menu_text_width(t, s),
                ),
                ContainerScreen::Smithing => {
                    let result = eternal_client_core::ui::smithing::build_smithing(
                        elements,
                        sw,
                        sh,
                        core.input.cursor_pos(),
                        &input,
                        container.click_kind(&game.recipe_book),
                        &container.slots,
                        &container.data,
                        &container.title,
                        container
                            .smithing
                            .as_ref()
                            .expect("smithing screen has state"),
                        partial_tick,
                        &game.cursor_item,
                        &mut game.inv_drag,
                        &mut game.inv_last_click,
                        gs,
                        &|t, s| gfx.renderer.menu_text_width(t, s),
                    );
                    *entity_preview = Some(result.armor_stand);
                    result.container
                }
                ContainerScreen::Stonecutter => {
                    let scroll = if bundle_scrolls { 0.0 } else { menu_scroll.1 };
                    let kind = container.click_kind(&game.recipe_book);
                    let result = eternal_client_core::ui::stonecutter::build_stonecutter(
                        elements,
                        sw,
                        sh,
                        core.input.cursor_pos(),
                        &input,
                        scroll,
                        kind,
                        &mut container.slots,
                        &mut container.data,
                        &container.title,
                        container
                            .stonecutter
                            .as_mut()
                            .expect("stonecutter screen has state"),
                        &game.registries,
                        core.menu.advanced_item_tooltips,
                        &game.cursor_item,
                        &mut game.inv_drag,
                        &mut game.inv_last_click,
                        gs,
                    );
                    // `SimpleSoundInstance.forUI`, at its 0.25 volume.
                    if result.button.is_some() {
                        core.audio
                            .play_ui_sound("ui.stonecutter.select_recipe", 0.25, 1.0);
                    }
                    result
                }
                ContainerScreen::Merchant => {
                    let scroll = if bundle_scrolls { 0.0 } else { menu_scroll.1 };
                    let kind = container.click_kind(&game.recipe_book);
                    let merchant = container
                        .merchant
                        .as_mut()
                        .expect("merchant screen has state");
                    let keys = {
                        use winit::keyboard::KeyCode as Key;
                        eternal_client_core::ui::merchant::Keys {
                            tab: core.input.key_just_pressed(Key::Tab),
                            shift: core.input.shift_held(),
                            up: core.input.key_just_pressed(Key::ArrowUp),
                            down: core.input.key_just_pressed(Key::ArrowDown),
                            left: core.input.key_just_pressed(Key::ArrowLeft),
                            right: core.input.key_just_pressed(Key::ArrowRight),
                            select: [Key::Enter, Key::Space, Key::NumpadEnter]
                                .into_iter()
                                .any(|key| core.input.key_just_pressed(key)),
                        }
                    };
                    let frame = eternal_client_core::ui::merchant::build_merchant(
                        elements,
                        sw,
                        sh,
                        core.input.cursor_pos(),
                        &input,
                        scroll,
                        keys,
                        kind,
                        &container.slots,
                        &container.title,
                        merchant,
                        &game.registries,
                        core.menu.advanced_item_tooltips,
                        &game.cursor_item,
                        &mut game.inv_drag,
                        &mut game.inv_last_click,
                        gs,
                        &|t, s| gfx.renderer.menu_text_width(t, s),
                    );
                    // Eternal: an index past a shrunken offer list is ignored.
                    if let Some(index) = frame.select_trade
                        && let Some(server_index) = usize::try_from(index)
                            .ok()
                            .and_then(|i| merchant.offers.get(i))
                            .map(|offer| offer.index)
                    {
                        core.audio.play_ui_sound("ui.button.click", 1.0, 1.0);
                        // `MerchantScreen.postButtonClick`: the payments move
                        // locally, then the server is told the trade.
                        merchant.select_trade(&mut container.slots, index);
                        let inv = container.inv_slots();
                        for (slot, stack) in container.slots[inv].iter().enumerate() {
                            game.player.inventory.set_slot(slot + 9, stack.clone());
                        }
                        connection.packet_tx.send(GamePacket::SelectTrade {
                            index: server_index,
                        });
                    }
                    frame.container
                }
                ContainerScreen::Grindstone => {
                    eternal_client_core::ui::workstation::build_grindstone(
                        elements,
                        sw,
                        sh,
                        core.input.cursor_pos(),
                        &input,
                        container.click_kind(&game.recipe_book),
                        &container.slots,
                        &container.title,
                        &game.cursor_item,
                        &mut game.inv_drag,
                        &mut game.inv_last_click,
                        gs,
                    )
                }
                ContainerScreen::CartographyTable => {
                    eternal_client_core::ui::workstation::build_cartography(
                        elements,
                        sw,
                        sh,
                        core.input.cursor_pos(),
                        &input,
                        container.click_kind(&game.recipe_book),
                        &container.slots,
                        &container.title,
                        &game.cursor_item,
                        &mut game.inv_drag,
                        &mut game.inv_last_click,
                        gs,
                    )
                }
                ContainerScreen::Loom => {
                    let scroll = if bundle_scrolls { 0.0 } else { menu_scroll.1 };
                    let kind = container.click_kind(&game.recipe_book);
                    let frame = eternal_client_core::ui::workstation::build_loom(
                        elements,
                        sw,
                        sh,
                        core.input.cursor_pos(),
                        &input,
                        scroll,
                        kind,
                        &container.slots,
                        &mut container.data,
                        &container.title,
                        container.loom.as_mut().expect("loom screen has state"),
                        &game.registries,
                        &game.cursor_item,
                        &mut game.inv_drag,
                        &mut game.inv_last_click,
                        gs,
                    );
                    let mut result = frame.container;
                    result.button = frame.pattern;
                    if frame.pattern.is_some() {
                        core.audio.play_ui_sound("ui.loom.select_pattern", 1.0, 1.0);
                    }
                    result
                }
                ContainerScreen::Beacon => {
                    let kind = container.click_kind(&game.recipe_book);
                    let frame = eternal_client_core::ui::workstation::build_beacon(
                        elements,
                        sw,
                        sh,
                        core.input.cursor_pos(),
                        &input,
                        kind,
                        &container.slots,
                        &container.data,
                        container.beacon.as_mut().expect("beacon screen has state"),
                        &game.cursor_item,
                        &mut game.inv_drag,
                        &mut game.inv_last_click,
                        gs,
                    );
                    let mut result = frame.container;
                    if let Some((primary, secondary)) = frame.confirm {
                        connection
                            .packet_tx
                            .send(GamePacket::SetBeacon { primary, secondary });
                    }
                    if frame.confirm.is_some() || frame.cancel {
                        core.audio.play_ui_sound("ui.button.click", 1.0, 1.0);
                        // `LocalPlayer.closeContainer`.
                        result.clicked_outside = true;
                    }
                    result
                }
                ContainerScreen::Mount { columns, entity } => {
                    let kind = container.click_kind(&game.recipe_book);
                    let frame = eternal_client_core::ui::mount::build_mount(
                        elements,
                        sw,
                        sh,
                        core.input.cursor_pos(),
                        &input,
                        kind,
                        columns,
                        entity,
                        &container.slots,
                        &container.title,
                        &game.cursor_item,
                        &mut game.inv_drag,
                        &mut game.inv_last_click,
                        gs,
                    );
                    *mount_portrait = Some((frame.portrait, frame.scale, container.mount_entity));
                    frame.container
                }
                ContainerScreen::Enchantment => {
                    let result = eternal_client_core::ui::enchantment::build_enchantment(
                        elements,
                        sw,
                        sh,
                        core.input.cursor_pos(),
                        &input,
                        &container.slots,
                        &container.data,
                        &container.title,
                        container
                            .enchant
                            .as_ref()
                            .expect("enchantment screen has state"),
                        partial_tick,
                        &game.registries,
                        game.player.experience_level,
                        eternal_game::player::is_creative(game.player.game_mode),
                        &game.cursor_item,
                        &mut game.inv_drag,
                        &mut game.inv_last_click,
                        gs,
                        &|t, s| gfx.renderer.menu_text_width(t, s),
                        &|t, s| gfx.renderer.menu_text_width_sga(t, s),
                    );
                    *book_preview = Some(result.book);
                    result.container
                }
            };
            if let Some(button_id) = result.button {
                connection.packet_tx.send(GamePacket::ContainerButtonClick {
                    container_id: container.id,
                    button_id: button_id as i32,
                });
            }
            (
                result.clicked_outside,
                result.ops,
                result.hovered,
                result.pointer,
            )
        } else {
            let result = eternal_client_core::ui::inventory::build_inventory(
                elements,
                sw,
                sh,
                core.input.cursor_pos(),
                &input,
                &game.player.inventory,
                &game.cursor_item,
                &mut game.inv_drag,
                &mut game.inv_last_click,
                gs,
                main_x_offset,
                recipe_book_visible.then_some(&mut deferred_recipe_cursor),
                effects,
            );
            *player_preview = Some(result.player_preview);
            (result.clicked_outside, result.ops, result.hovered, false)
        };

        if let Some((spec, _)) = recipe_context.as_ref()
            && ops
                .iter()
                .filter_map(|op| op.slot_num())
                .any(|slot| spec.crafting_slots.contains(&(slot as usize)))
        {
            game.recipe_book_ui
                .crafting_slot_clicked(&mut game.recipe_book);
        }

        if let (Some((spec, _)), Some(frame)) = (recipe_context.as_ref(), recipe_frame) {
            eternal_client_core::ui::recipe_book::render(
                elements,
                &mut game.recipe_book_ui,
                &game.recipe_book,
                *spec,
                frame,
                sw,
                sh,
                gs,
                cursor,
                core.input.ctrl_held(),
                &|t, s| gfx.renderer.menu_text_width(t, s),
            );
            if frame.visible {
                let shown_cursor = if hide_main_for_book {
                    &game.cursor_item
                } else {
                    &deferred_recipe_cursor
                };
                eternal_client_core::ui::container::push_cursor_stack(
                    elements,
                    cursor,
                    frame.panel_scale,
                    shown_cursor,
                );
            }
        }

        // Eternal: the search box, sorting and hotbar locks
        // (`ui/item_extras.rs`).
        let (clicked_outside, ops) = {
            use eternal_client_core::ui::item_extras;
            let mut ops = ops;
            let mut clicked_outside = clicked_outside;
            let search = item_extras::SearchInput {
                cursor: core.input.cursor_pos(),
                clicked: raw_left,
                enter: core.input.key_just_pressed(winit::keyboard::KeyCode::Enter),
                text_events: &text_events,
                width_fn: &|t, s| gfx.renderer.menu_text_width(t, s),
            };
            if item_extras::search_frame(elements, search) {
                ops.clear();
                clicked_outside = false;
            }
            if sort_middle_pressed
                && !eternal_game::player::is_creative(game.player.game_mode)
                && let Some(slot) = hovered
            {
                let slots = game.menu_slots();
                let n = slots.len() as u16;
                let storage = matches!(
                    game.open_container.as_ref().map(|c| c.screen),
                    Some(
                        ContainerScreen::Chest { .. }
                            | ContainerScreen::ShulkerBox
                            | ContainerScreen::Hopper
                            | ContainerScreen::Dispenser
                    )
                );
                let (container, main) = match &game.open_container {
                    None => (None, 9..36),
                    Some(_) => (
                        storage.then_some(0..n.saturating_sub(36)),
                        n.saturating_sub(36)..n.saturating_sub(9),
                    ),
                };
                let kind = game
                    .open_container
                    .as_ref()
                    .map_or(ContainerKind::Player, |c| c.click_kind(&game.recipe_book));
                if item_extras::middle_click(slot, kind, slots, &game.cursor_item, container, main)
                {
                    ops.retain(|op| {
                        !matches!(op, eternal_game::player::click::ClickOperation::Clone(_))
                    });
                }
            }
            item_extras::filter_locked(&mut ops);
            // Eternal: a sort's next click, between Controls' Sort Delay Min
            // and Max.
            let controls = &core.menu.controls;
            let sort_click = item_extras::next_sort_click(
                Instant::now(),
                controls.sort_delay_ms.into()..=controls.sort_delay_max_ms.into(),
                game.menu_slots(),
                &game.cursor_item,
                !ops.is_empty(),
            );
            let sorting = sort_click.is_some();
            ops.extend(sort_click);
            // Eternal: Mouse Tweaks' wheel over a slot, with the cursor
            // empty and no click, sort or bundle scroll in the way.
            if ops.is_empty()
                && !sorting
                && menu_scroll.1 != 0.0
                && !bundle_scrolls
                && !item_extras::search_focused()
                && let Some(slot) = hovered
            {
                let slots = game.menu_slots();
                let n = slots.len() as u16;
                let storage = matches!(
                    game.open_container.as_ref().map(|c| c.screen),
                    Some(
                        ContainerScreen::Chest { .. }
                            | ContainerScreen::ShulkerBox
                            | ContainerScreen::Hopper
                            | ContainerScreen::Dispenser
                    )
                );
                let sides = match &game.open_container {
                    None => Some(eternal_client_core::ui::mouse_tweaks::Sides {
                        above: 9..36,
                        below: 36..45,
                    }),
                    Some(_) if storage => Some(eternal_client_core::ui::mouse_tweaks::Sides {
                        above: 0..n.saturating_sub(36),
                        below: n.saturating_sub(36)..n,
                    }),
                    Some(_) => None,
                };
                if let Some(sides) = sides
                    && !eternal_game::player::is_creative(game.player.game_mode)
                {
                    let kind = game
                        .open_container
                        .as_ref()
                        .map_or(ContainerKind::Player, |c| c.click_kind(&game.recipe_book));
                    ops.extend(eternal_client_core::ui::mouse_tweaks::wheel(
                        kind,
                        slots,
                        &game.cursor_item,
                        slot,
                        menu_scroll.1,
                        &sides,
                    ));
                }
            }
            (clicked_outside, ops)
        };
        *close_inventory = clicked_outside;
        *screen_pointer = pointer;

        let menu_id = game.open_container.as_ref().map_or(0, |c| c.id);
        // Vanilla `onMouseClickAction`: a shift-click or number-key swap on a
        // bundle unselects it before the click goes out.
        for op in &ops {
            use eternal_game::player::click::{ClickOperation, QuickMoveClick};
            let slot = match op {
                ClickOperation::QuickMove(
                    QuickMoveClick::Left { slot } | QuickMoveClick::Right { slot },
                ) => *slot,
                ClickOperation::Swap(click) => click.source_slot,
                _ => continue,
            };
            if is_bundle_slot(game, slot) {
                toggle_bundle_selection(
                    game,
                    &connection.packet_tx,
                    menu_id,
                    slot,
                    0,
                    eternal_game::player::bundle::NO_SELECTION,
                );
            }
        }
        send_container_clicks(game, connection, &core.audio, ops);

        let bundle_tooltip = bundle_slot_hover(
            elements,
            game,
            &connection.packet_tx,
            gfx.renderer.render_assets(),
            menu_id,
            hovered,
            0,
            false,
            menu_scroll,
            (core.input.cursor_pos(), sw, sh, gs),
        );
        if !bundle_tooltip
            && let Some(slot) = hovered
            && game.cursor_item.is_empty()
            && let Some(stack) = game
                .menu_slots()
                .get(usize::from(slot))
                .and_then(pomme_item::ItemStack::as_present)
        {
            eternal_client_core::ui::common::push_stack_tooltip(
                elements,
                stack,
                &game.registries,
                core.menu.advanced_item_tooltips,
                core.input.cursor_pos(),
                sw,
                sh,
                gs,
            );
        }
        if let Some(lines) = effect_tooltip {
            eternal_client_core::ui::common::push_tooltip_lines(
                elements, cursor, sw, sh, gs, lines,
            );
        }
        core.input.clear_just_pressed_actions();
    }
}

/// The creative inventory while it is open and no server dialog covers it
/// (vanilla `CreativeModeInventoryScreen`).
#[allow(clippy::too_many_arguments, unused_variables)]
pub(super) fn creative_screen(
    core: &mut AppCore,
    dt: f32,
    raw_dt: f32,
    gfx: &mut Gfx,
    connection: &ConnectionHandle,
    game: &mut GameState,
    elements: &mut Vec<MenuElement>,
    sw: f32,
    sh: f32,
    gs: f32,
    text_events: &[eternal_client_core::ui::text_edit::TextInputEvent],
    dialog_open: bool,
    player_preview: &mut Option<eternal_render::renderer::PlayerPreview>,
) {
    if game.creative_inventory_open && !dialog_open {
        eternal_gui::mark(&*elements, "screen.creative");
        // Vanilla `addSlotListener` broadcasts as the screen opens.
        if std::mem::take(&mut game.creative_listener_added) {
            broadcast_creative_slots(game, connection);
        }
        let cursor = core.input.cursor_pos();
        let clicked = core.input.left_just_pressed();
        let middle_clicked = core
            .input
            .key_bindings
            .inputs_for_action(Action::PickBlock)
            .any(|key| {
                (!game.wants_text_input() || !matches!(key, InputKey::Keyboard(_)))
                    && core.input.input_just_pressed(key)
            });
        let right_clicked = core.input.right_just_pressed();
        let scroll = core.input.consume_menu_scroll_xy();
        let (scroll_delta, bundle_scroll) = if bundle_takes_scroll(game) {
            (0.0, scroll)
        } else {
            (scroll.1, (0.0, 0.0))
        };
        let mut bundle = game.bundle_click(0);
        // `typed`/`backspace` come from the frame's single drain up top; a
        // second drain here would always read empty.
        // Vanilla's focused search box takes every key, the drop key included.
        let drop = (!game.wants_text_input() && core.input.drop_key_just_pressed())
            .then(|| core.input.ctrl_held());
        let (effects, effect_tooltip) = game.screen_effects(sw, sh, gs, cursor, &|spans, s| {
            gfx.renderer.menu_spans_width(spans, s)
        });
        let operator_tab =
            core.menu.controls.operator_items_tab && game.player.can_use_game_master_blocks();
        game.creative_state.set_operator_tab(operator_tab.then(|| {
            eternal_client_core::ui::creative_inventory::operator_stacks(
                &game.registries,
                &game.placeable_paintings,
            )
        }));
        let action = eternal_client_core::ui::creative_inventory::build_creative_inventory(
            elements,
            &mut game.creative_state,
            sw,
            sh,
            cursor,
            clicked,
            middle_clicked,
            right_clicked,
            scroll_delta,
            text_events,
            core.input.action_input_just_pressed(Action::OpenChat),
            core.input.hotbar_key_just_pressed(),
            core.input.action_input_just_pressed(Action::SwapOffhand),
            drop,
            game.player.drop_spam.can_drop(),
            &game.player.inventory,
            &game.registries,
            gs,
            core.menu.advanced_item_tooltips,
            core.input.left_held(),
            core.input.right_held(),
            core.input.action_held(Action::PickBlock),
            core.input.cursor_moved_this_frame(),
            core.input.shift_held(),
            &|t, s| gfx.renderer.menu_text_width(t, s),
            effects,
            &mut bundle,
        );
        game.finish_bundle_click(0, bundle, &core.audio);
        if let Some(lines) = effect_tooltip {
            eternal_client_core::ui::common::push_tooltip_lines(
                elements, cursor, sw, sh, gs, lines,
            );
        }
        *player_preview = eternal_client_core::ui::creative_inventory::player_preview(
            &game.creative_state,
            sw,
            sh,
            cursor,
            &game.player.inventory,
            gs,
        );
        match action {
            eternal_client_core::ui::creative_inventory::CreativeAction::SetSlot(
                slot_num,
                item,
            ) => {
                set_creative_slot(game, connection, slot_num, item);
                broadcast_creative_slots(game, connection);
            }
            eternal_client_core::ui::creative_inventory::CreativeAction::SetSlots(items) => {
                for (slot_num, item) in items {
                    set_creative_slot(game, connection, slot_num, item);
                }
                broadcast_creative_slots(game, connection);
            }
            // The swing of `player.drop` goes first, then the dropped stack,
            // then the slot it left.
            // TODO: vanilla's client `LivingEntity.drop` also starts the local
            // arm swing; only the packet is sent here, as for the world drop.
            eternal_client_core::ui::creative_inventory::CreativeAction::DropItem(item) => {
                send_use_swing(&connection.packet_tx, InteractionHand::MainHand);
                drop_creative_item(game, connection, item);
            }
            eternal_client_core::ui::creative_inventory::CreativeAction::DropSlot {
                slot,
                dropped,
                remaining,
            } => {
                send_use_swing(&connection.packet_tx, InteractionHand::MainHand);
                drop_creative_item(game, connection, dropped);
                set_creative_slot(game, connection, slot, remaining);
            }
            eternal_client_core::ui::creative_inventory::CreativeAction::None => {}
        }
        bundle_slot_hover(
            elements,
            game,
            &connection.packet_tx,
            gfx.renderer.render_assets(),
            0,
            game.creative_state.hovered_slot,
            game.creative_state.bundle_packet_offset(),
            true,
            bundle_scroll,
            (cursor, sw, sh, gs),
        );
        core.input.clear_just_pressed_actions();
    }
}

/// The pause menu, in-game Settings and the death screen while one is open and
/// no server dialog covers it (vanilla `PauseScreen`, `DeathScreen`).
#[allow(clippy::too_many_arguments, unused_variables)]
pub(super) fn game_menus(
    core: &mut AppCore,
    dt: f32,
    raw_dt: f32,
    gfx: &mut Gfx,
    connection: &ConnectionHandle,
    game: &mut GameState,
    elements: &mut Vec<MenuElement>,
    sw: f32,
    sh: f32,
    gs: f32,
    enter: bool,
    tab: bool,
    dialog_open: bool,
    pause_action: &mut PauseAction,
    death_action: &mut DeathAction,
) {
    if game.options_from_game && !dialog_open {
        eternal_gui::mark(&*elements, &core.menu.surface_name());
        core.menu.server_render_distance = game.server_render_distance;
        // Eternal: the Social Interactions screen lists the tab list's players.
        if core.menu.is_social_screen() {
            core.menu.set_social_players(
                eternal_client_core::ui::social::online_players(&game.tab_list),
                core.user.uuid,
            );
        }
        let mut menu_input = core.build_menu_input(dt);
        // Chat consumed the enter/tab latches earlier this frame; hand them on.
        if !menu_input.binding_capture {
            menu_input.enter = enter;
            menu_input.tab = tab;
        }
        let r = &gfx.renderer;
        let result = core
            .menu
            .build(sw, sh, &menu_input, &mut core.input.key_bindings, |t, s| {
                r.menu_text_width(t, s)
            });
        elements.extend(result.elements);
        // Eternal: the Modrinth screens' pictures, uploaded from the pause menu
        // too.
        if let Some(images) = core.menu.menu_atlas_images() {
            gfx.renderer.update_favicon_atlas(&images);
        }
        core.input.clear_just_pressed_actions();
        core.sync_display_mode(&gfx.window);
    } else if let Some(win) = game.win_screen.as_mut() {
        // Its end portal covers everything drawn before it.
        elements.clear();
        eternal_gui::mark(&*elements, "screen.credits");
        let r = &gfx.renderer;
        let finished = win.build(
            elements,
            sw,
            sh,
            gs,
            dt,
            credits_key_mask(|code| core.input.key_pressed(code)),
            credits_key_mask(|code| core.input.key_just_pressed(code)),
            &|spans| r.menu_spans_width(spans, common::FONT_SIZE),
        );
        if finished {
            // The `onFinished` `ClientPacketListener` gave it.
            game.win_screen = None;
            core.send_respawn(connection, game);
            core.apply_cursor_grab(&gfx.window, Some(game));
        }
    } else if game.death_screen_open && !dialog_open {
        eternal_gui::mark(&*elements, "screen.death");
        let cursor = core.input.cursor_pos();
        let clicked = core.input.left_just_pressed() && !game.respawn_sent;
        *death_action = if game.death_confirm {
            death::build_death_confirm(
                elements,
                sw,
                sh,
                cursor,
                clicked,
                gs,
                death::buttons_ready(game.death_confirm_ticks),
            )
        } else {
            let buttons_enabled =
                !game.respawn_sent && death::buttons_ready(game.death_screen_ticks);
            let r = &gfx.renderer;
            death::build_death_screen(
                elements,
                sw,
                sh,
                cursor,
                clicked,
                gs,
                &game.death_message,
                game.player.score,
                game.hardcore,
                buttons_enabled,
                &|t, s| r.menu_text_width(t, s),
            )
        };
        core.input.clear_just_pressed_actions();
    } else if game.paused && !matches!(game.pause_screen, PauseScreen::Hidden) && !dialog_open {
        eternal_gui::mark(&*elements, "screen.pause");
        let cursor = core.input.cursor_pos();
        let clicked = core.input.left_just_pressed();
        // Vanilla `PauseScreen.extractBackground`: blurred while the menu
        // shows; F3+Esc's hidden pause draws nothing.
        elements.push(MenuElement::BlurBackground);
        // Eternal: Advancements and Statistics draw over the pause menu.
        if matches!(
            game.pause_screen,
            PauseScreen::Advancements | PauseScreen::Statistics
        ) {
            let (_, scroll) = core.input.consume_menu_scroll_xy();
            let input = eternal_client_core::ui::progress::ProgressInput {
                cursor,
                clicked,
                held: core.input.left_held(),
                scroll,
                text_width: &|t, s| gfx.renderer.menu_text_width(t, s),
            };
            let action = if game.pause_screen == PauseScreen::Advancements {
                // Eternal: `select_advancements_tab`.
                if let Some(tab) = game.server.pending_tab.take()
                    && !game.progress.select_root(game.toasts.advancements(), &tab)
                {
                    game.server.pending_tab = Some(tab);
                }
                eternal_client_core::ui::progress::build_advancements(
                    elements,
                    sw,
                    sh,
                    gs,
                    &input,
                    game.toasts.advancements(),
                    &mut game.progress,
                )
            } else {
                eternal_client_core::ui::progress::build_statistics(
                    elements,
                    sw,
                    sh,
                    gs,
                    &input,
                    &mut game.progress,
                )
            };
            if action == eternal_client_core::ui::progress::ProgressAction::Back {
                *pause_action = PauseAction::Back;
            }
        } else {
            // Eternal: Tab and Enter, which the window hands the pause menu
            // (`App::window_event`).
            game.pause_focus
                .begin(tab, core.input.shift_held(), enter, clicked);
            *pause_action = pause::build_pause_menu(
                elements,
                sw,
                sh,
                cursor,
                clicked,
                gs,
                game.pause_screen,
                game.server_render_distance,
                game.singleplayer,
                // Eternal: Benchmark only with developer tools on.
                core.menu.dev_tools,
                if eternal_client_core::online::local_world_port() != 0 {
                    pause::HostButton::Share {
                        on: eternal_client_core::friends::sharing::is_sharing(),
                    }
                } else {
                    pause::HostButton::Lan {
                        open: eternal_client_core::online::lan_port() != 0,
                    }
                },
                !game.server_links.is_empty(),
                &mut game.pause_focus,
            );
            if *pause_action != PauseAction::None {
                game.pause_focus.focus = None;
            }
        }
        core.input.clear_just_pressed_actions();
    }
}

/// The HUD while the GUI shows (vanilla `Hud.extractRenderState`): camera
/// overlays, the contextual bar, the attack indicator and the rest of the
/// hotbar area.
#[allow(clippy::too_many_arguments, unused_variables)]
pub(super) fn hud(
    core: &mut AppCore,
    dt: f32,
    raw_dt: f32,
    gfx: &mut Gfx,
    connection: &ConnectionHandle,
    game: &mut GameState,
    elements: &mut Vec<MenuElement>,
    sw: f32,
    sh: f32,
    gs: f32,
    partial_tick: f32,
    benchmark_running: bool,
) {
    if !benchmark_running && !game.hide_gui {
        // Vanilla Hud.extractCameraOverlays: vignette, pumpkin, and portal
        // draw under everything else in the HUD.
        let portal_intensity = game
            .player
            .prev_portal_effect_intensity
            .lerp(game.player.portal_effect_intensity, partial_tick);
        let border_warning = game
            .world_border
            .warning_strength(game.player.position.x, game.player.position.z);
        hud::build_camera_overlays(
            elements,
            sw,
            sh,
            core.menu.vignette.then_some(game.vignette_brightness),
            gfx.renderer.is_first_person() && head_is_carved_pumpkin(&game.player),
            portal_intensity,
            border_warning,
            // Eternal: the spyglass scope and the powder snow outline.
            {
                let scoping = gfx.renderer.is_first_person() && game.interaction.is_scoping();
                let scale = eternal_client_core::ui::camera_overlays::scope_scale(scoping);
                scoping.then_some(scale)
            },
            eternal_client_core::ui::camera_overlays::percent_frozen(game.player.ticks_frozen),
            eternal_client_core::ui::camera_overlays::nausea_strength(
                game.player.effects.duration("nausea"),
            ),
            eternal_client_core::ui::camera_overlays::low_health_strength(
                core.menu.low_health_warning,
                game.player.health,
                game.player.max_health,
            ),
        );
        let is_survival = eternal_game::player::is_survival(game.player.game_mode);
        let air_bubbles = hud::air_bubbles(game.player.air_supply, game.player.eyes_in_water)
            .filter(|_| is_survival);
        // The pop sound only plays while the bubbles render (HUD visible).
        if let Some(bubbles) = &air_bubbles {
            if !game.player.eyes_in_water {
                game.last_bubble_pop_sound_played = 0;
            } else if bubbles.is_popping && game.last_bubble_pop_sound_played != bubbles.popping_pos
            {
                let volume = 0.5 + 0.1 * (bubbles.empty - 3 + 1).max(0) as f32;
                let pitch = 1.0 + 0.1 * (bubbles.empty - 5 + 1).max(0) as f32;
                core.audio.play_world_sound(
                    &SoundRef::event("ui.hud.bubble_pop"),
                    CATEGORY_PLAYERS,
                    game.player.position,
                    volume,
                    pitch,
                    fastrand::u64(..),
                );
                game.last_bubble_pop_sound_played = bubbles.popping_pos;
            }
        }
        // Contextual bar choice (vanilla Hud.nextContextualInfoState): the
        // jump bar takes the slot while controlling a saddled mount, the
        // locator bar while waypoints are tracked; an active jump charge or
        // an XP change within 100 ticks outprioritizes the locator.
        enum BarChoice {
            Jump,
            Xp,
            Locator,
            Empty,
        }
        let can_jump_bar = game.riding_jumpable_vehicle();
        let jump_charge = game.player.jump_riding_scale;
        let xp_prioritized =
            is_survival && game.xp_display_start_tick + 100 > game.tick_count as i64;
        let bar_choice = if game.waypoints.has_waypoints() {
            if can_jump_bar && jump_charge > 0.0 {
                BarChoice::Jump
            } else if xp_prioritized {
                BarChoice::Xp
            } else {
                BarChoice::Locator
            }
        } else if can_jump_bar {
            BarChoice::Jump
        } else if is_survival {
            BarChoice::Xp
        } else {
            BarChoice::Empty
        };
        let show_locator = matches!(bar_choice, BarChoice::Locator);
        let locator_dots = if show_locator {
            let (yaw_deg, pitch_deg) = gfx.renderer.camera_effective_look_deg();
            let cam = eternal_game::world::waypoints::WaypointCamera {
                position: gfx.renderer.camera_render_position(),
                yaw_deg,
                pitch_deg,
                view_rot_proj: gfx.renderer.locator_projection(),
                fov_y_deg: gfx.renderer.camera_fov_degrees(),
            };
            let store = &game.entity_store;
            let entity_eye_pos = |uuid: &uuid::Uuid| {
                store.player_by_uuid(uuid).map(|e| {
                    let block_pos = glam::IVec3::new(
                        e.position.x.floor() as i32,
                        e.position.y.floor() as i32,
                        e.position.z.floor() as i32,
                    );
                    (block_pos, *e.eye_position(partial_tick))
                })
            };
            game.waypoints.extract_dots(
                &cam,
                *game.player.position,
                core.user.uuid,
                &entity_eye_pos,
            )
        } else {
            Vec::new()
        };
        let bar = match bar_choice {
            BarChoice::Jump => hud::ContextualBarKind::JumpableVehicle {
                charge: jump_charge,
            },
            BarChoice::Xp => hud::ContextualBarKind::Experience,
            BarChoice::Locator => hud::ContextualBarKind::Locator {
                dots: &locator_dots,
                arrow_frame_1: game.tick_count % 14 >= 10,
            },
            BarChoice::Empty => hud::ContextualBarKind::Empty,
        };
        // Vanilla `renderMaxAttackIndicator`: the picked entity is living
        // (the `living` lookup, as frames and fireballs are picked too, less
        // a boat, which that store keeps), alive, at full charge, and the
        // weapon is slow enough to matter (delay > 5).
        // TODO: vanilla also skips it when the active item's ATTACK_RANGE
        // component says the hit is out of range (spears).
        let delay =
            eternal_game::player::interaction::attack_strength_delay(&game.player.attributes);
        let scale = game.interaction.attack_strength_scale(delay);
        let show_full = scale >= 1.0
            && delay > 5.0
            && matches!(game.interaction.target, Some(HitResult::Entity(hit))
                if game
                    .entity_store
                    .living
                    .get(&hit.entity_id)
                    .is_some_and(|e| !eternal_game::entity::is_boat(e.entity_type) && e.health > 0.0));
        let attack = hud::AttackIndicatorState {
            mode: core.menu.attack_indicator,
            scale,
            show_full,
        };
        eternal_gui::mark(&*elements, "hud");
        if eternal_game::player::is_spectator(game.player.game_mode) {
            eternal_client_core::ui::spectator_menu::build_spectator_menu(
                elements,
                &mut game.spectator,
                &game.tab_list,
                sw,
                sh,
                gs,
                &|t, s| gfx.renderer.menu_text_width(t, s),
            );
        }
        // Eternal: Hotbar Height, read by the HUD and chat.
        eternal_client_core::ui::raised::set(core.menu.hotbar_height);
        hud::build_hud(
            elements,
            sw,
            sh,
            core.input.selected_slot(),
            game.player.health,
            game.player.absorption,
            game.player.max_health,
            game.hardcore,
            game.player.food,
            game.player.armor,
            air_bubbles,
            game.player.eyes_in_water,
            game.vehicle_health(),
            game.tick_count,
            game.player.experience_level,
            game.player.experience_progress,
            bar,
            game.player.game_mode,
            spectator_crosshair(game),
            game.player.inventory.hotbar_slots(),
            game.player.inventory.offhand(),
            HANDS.map(|hand| game.interaction.item_use(hand)),
            core.menu.main_hand_right(),
            game.tool_highlight_timer,
            game.shown_action_bar(),
            &|spans, s| gfx.renderer.menu_spans_width(spans, s),
            &game.scoreboard,
            &game.player.effects,
            game.effects_screen_panel(sw, sh, gs).is_some_and(|panel| {
                eternal_client_core::ui::effects_in_inventory::can_see_effects(&panel, sw)
            }),
            &game.boss_bars,
            game.show_debug,
            // Eternal: "first person" here only gates the crosshair,
            // which Zoom or a plugin may hide.
            gfx.renderer.is_first_person()
                && !core.plugins.view().hide_crosshair
                && !core.zoom.view().hide_crosshair,
            gs,
            &attack,
            &|t, s| gfx.renderer.menu_text_width(t, s),
        );
        // Eternal: the book under the crosshair on a lectern or shelf.
        if core.menu.controls.book_tooltip && game.world_has_pointer() {
            crate::app::phases::book_hover::build(game, elements, sw, sh, gs);
        }
        if core.input.touch().seen() && game.world_has_pointer() {
            let layout = input::touch::TouchLayout {
                width: sw,
                height: sh,
                gs,
            };
            eternal_client_core::ui::touch_controls::build_touch_controls(
                elements,
                &layout,
                core.input.touch(),
            );
        }
    }
}

/// Chat, drawn while the GUI shows or chat is open (vanilla `ChatComponent`
/// and `ChatScreen`).
#[allow(clippy::too_many_arguments, unused_variables)]
pub(super) fn chat_overlay(
    core: &mut AppCore,
    dt: f32,
    raw_dt: f32,
    gfx: &mut Gfx,
    connection: &ConnectionHandle,
    game: &mut GameState,
    elements: &mut Vec<MenuElement>,
    sw: f32,
    sh: f32,
    gs: f32,
) {
    if !game.hide_gui || game.chat.is_focused() {
        let dialog_open = game.dialog_open();
        let command_tree = game.command_tree.clone();
        // Vanilla `ChatScreen.mouseClicked` offers the click to the chat's own
        // targets before its widgets.
        let chat_takes_click = game
            .chat
            .hovering_clickable(core.input.cursor_pos(), core.input.shift_held());
        // Eternal: faces for the lines that arrived since last frame.
        if core.menu.chat_options.heads {
            let tab_list = &game.tab_list;
            game.chat.resolve_heads(|name| {
                tab_list
                    .players
                    .values()
                    .find(|player| player.name == name)
                    .map(|player| player.uuid.to_string())
            });
        }
        eternal_gui::mark(&*elements, "chat");
        let chat_action = game.chat.build(
            elements,
            eternal_client_core::ui::chat::ChatBuildContext {
                screen_w: sw,
                screen_h: sh,
                gui_scale: gs,
                cursor: core.input.cursor_pos(),
                covered: dialog_open,
                clicked: core.input.left_just_pressed(),
                // Eternal: right-click copies a chat line.
                right_clicked: core.input.right_just_pressed(),
                shift: core.input.shift_held(),
                command_tree: command_tree.as_deref(),
                advanced_item_tooltips: core.menu.advanced_item_tooltips,
                key_bindings: &core.input.key_bindings,
                text_width_fn: &|t, s| gfx.renderer.menu_text_width(t, s),
                spans_width_fn: &|spans, s| gfx.renderer.menu_spans_width(spans, s),
            },
        );
        if let Some(action) = chat_action {
            handle_chat_ui_action(action, core, connection, game);
        }
        if game.chat.is_in_bed() && !dialog_open && !game.chat.has_pending_modal_prompt() {
            let hovered = common::push_button(
                elements,
                core.input.cursor_pos(),
                sw / 2.0 - 100.0 * gs,
                sh - 40.0 * gs,
                200.0 * gs,
                20.0 * gs,
                gs,
                common::FONT_SIZE * gs,
                eternal_text::lang::translate("multiplayer.stopSleeping").unwrap_or("Leave Bed"),
                true,
            );
            if hovered && core.input.left_just_pressed() && !chat_takes_click {
                core.audio.play_ui_click();
                game.stop_sleeping_requested = true;
            }
        }
    }
}

/// Eternal: the chunk-load benchmark's result screen, while one is shown.
#[allow(clippy::too_many_arguments, unused_variables)]
pub(super) fn chunk_load_results(
    core: &mut AppCore,
    dt: f32,
    raw_dt: f32,
    gfx: &mut Gfx,
    connection: &ConnectionHandle,
    game: &mut GameState,
    elements: &mut Vec<MenuElement>,
    sw: f32,
    sh: f32,
    gs: f32,
) {
    if let Some(ref result) = game.chunk_load_result {
        let rd_line = if result.effective_rd != result.target_rd {
            format!(
                "Render Distance: {} (server-capped to {})",
                result.target_rd, result.effective_rd
            )
        } else if result.achieved_rd < result.target_rd {
            format!(
                "Render Distance: {} (server loaded ~{})",
                result.target_rd, result.achieved_rd
            )
        } else {
            format!("Render Distance: {}", result.target_rd)
        };
        let mut lines = vec![
            rd_line,
            format!(
                "Loaded {} chunks in {:.2}s (avg of {} runs)",
                result.chunk_count, result.load_secs, result.runs
            ),
            format!(
                "{:.0} chunks/sec - first chunk in {:.2}s",
                result.chunks_per_sec, result.time_to_first_secs
            ),
            format!(
                "Frame while loading: avg {:.1}ms / worst {:.1}ms",
                result.avg_frame_ms, result.worst_frame_ms
            ),
            format!("GPU: {} / Vulkan {}", result.gpu, result.vulkan),
            format!(
                "{} {} / {} threads / v{} / {}x{}",
                result.os,
                result.arch,
                result.cpu_threads,
                result.version,
                result.resolution[0],
                result.resolution[1],
            ),
            "Saved to chunk_load.json".to_string(),
        ];
        if eternal_client_core::benchmark::is_debug_build() {
            lines.push("Debug build - frame times are not representative".to_string());
        }
        let json = serde_json::to_string_pretty(result).unwrap_or_default();
        let status = game.chunk_load_upload.as_ref().map(|h| {
            h.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone()
        });
        let action = common::push_results_overlay(
            elements,
            sw,
            sh,
            gs,
            sh / 2.0 - 100.0,
            "Chunk Load Complete",
            &lines,
            status.as_ref(),
            core.input.cursor_pos(),
            core.input.left_just_pressed(),
            core.input.escape_pressed(),
        );
        apply_result_action(action, ResultKind::ChunkLoad, status, json, core, gfx, game);
    }
}
