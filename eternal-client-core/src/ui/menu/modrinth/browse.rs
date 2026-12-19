// Eternal: the Modrinth search screen. GPL-3.0-or-later.

use eternal_input::input::key_bindings::KeyBindings;
use eternal_modrinth::api::Kind;
use eternal_render::renderer::pipelines::menu_overlay::MenuElement;

use super::state::{Event, Img};
use super::widgets::{self, DIM, GREEN, GREY, RED, YELLOW};
use crate::ui::common::{self, WHITE};
use crate::ui::menu::helpers::{push_field_hint, push_scrollbar};
use crate::ui::menu::servers::TextTarget;
use crate::ui::menu::{MainMenu, MainMenuResult, MenuAction, MenuInput, Screen};

impl MainMenu {
    /// The folder packs of the open kind land in.
    pub fn modrinth_dir(&self) -> std::path::PathBuf {
        match self.modrinth.kind() {
            Kind::ResourcePack => self.packs_dir.clone(),
            Kind::Shader => self.shader_packs_dir.clone(),
            // Not scanned or installed into: the world adds these itself.
            Kind::ServerMod | Kind::ServerPlugin => self.saves_dir.clone(),
        }
    }

    /// What a finished download changes outside the browser.
    pub fn handle_modrinth_events(&mut self, events: Vec<Event>, key_bindings: &KeyBindings) {
        for event in events {
            let Event::Installed {
                kind,
                file_name,
                replaced,
            } = event;
            match kind {
                Kind::ResourcePack => self.rescan_packs = true,
                Kind::ServerMod | Kind::ServerPlugin => {}
                Kind::Shader => {
                    // An updated pack that was selected stays selected.
                    if let Some(old) = replaced
                        && self.shader_pack.as_deref() == Some(old.as_str())
                    {
                        self.shader_pack = Some(file_name);
                        self.save_settings(key_bindings);
                    }
                }
            }
        }
    }

    pub fn build_modrinth_browse(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        measure: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let dir = self.modrinth_dir();
        let events = self.modrinth.tick(&dir);
        self.handle_modrinth_events(events, key_bindings);
        if input.escape {
            // Eternal: Esc closes the Filters panel first.
            if self.modrinth.filters_open {
                self.modrinth.filters_open = false;
            } else {
                return self.leave_modrinth(key_bindings);
            }
        }

        let gs = self.gui_scale(sw, sh);
        let fs = common::FONT_SIZE * gs;
        let cursor = input.cursor;
        let clicked = input.clicked;
        let cx = sw / 2.0;
        let col_w = (sw - 16.0 * gs).min(340.0 * gs);
        let col_x = cx - col_w / 2.0;
        let mut elements = vec![MenuElement::BlurBackground];
        let mut hovered_any = false;
        common::push_menu_background(&mut elements, sw, sh);
        elements.push(MenuElement::Rect {
            x: 0.0,
            y: 0.0,
            w: sw,
            h: sh,
            corner_radius: 0.0,
            color: [0.0, 0.0, 0.0, 0.45],
        });

        let kind = self.modrinth.kind();
        // Eternal: what the browser is for, and for a world's server which
        // loader and version its results are made for.
        let title = match kind {
            Kind::ServerMod | Kind::ServerPlugin => format!(
                "{} for {} {}",
                kind.title(),
                if kind == Kind::ServerMod {
                    "Fabric"
                } else {
                    "Paper"
                },
                self.modrinth.game_version.as_deref().unwrap_or_default()
            ),
            _ => kind.title().to_owned(),
        };
        elements.push(MenuElement::Text {
            x: cx,
            y: 6.0 * gs,
            text: title,
            scale: fs,
            color: WHITE,
            centered: true,
        });
        let subtitle = match kind {
            Kind::ServerMod => "Server-side mods only: Eternal Client runs no client mods.",
            Kind::ServerPlugin => "Paper plugins run on the server only.",
            _ => "From Modrinth",
        };
        elements.push(MenuElement::Text {
            x: cx,
            y: 6.0 * gs + fs + 2.0 * gs,
            text: subtitle.into(),
            scale: fs,
            color: DIM,
            centered: true,
        });

        // The search box, full width.
        let row_h = 18.0 * gs;
        let ctrl_y = 6.0 * gs + 2.0 * fs + 8.0 * gs;
        let gap = 3.0 * gs;
        self.text_field(
            &mut elements,
            TextTarget::ModrinthSearch,
            0,
            input,
            col_x,
            ctrl_y,
            col_w,
            row_h,
            fs,
            gs,
            measure,
        );
        push_field_hint(
            &mut elements,
            &self.modrinth_search,
            self.focused_field == Some(0),
            col_x,
            ctrl_y,
            row_h,
            fs,
            gs,
            "Search Modrinth...",
        );
        let text = self.modrinth_search.value().to_owned();
        self.modrinth.typed_text(&text);

        // Filters, sort and version on one row, then the chosen categories
        // as chips that take themselves off when clicked.
        let bar_y = ctrl_y + row_h + 4.0 * gs;
        let bar_h = 14.0 * gs;
        let groups = self.modrinth.category_groups();
        let chosen = self.modrinth.selected.len();
        let filters_label = if chosen > 0 {
            format!("Filters ({chosen})")
        } else {
            "Filters".to_owned()
        };
        let sort_label = format!("Sort: {}", self.modrinth.sort.label());
        // A world server's version is its own; it can't be widened.
        let version_label = match &self.modrinth.game_version {
            Some(v) => v.clone(),
            None => "All versions".to_owned(),
        };
        let mut bx = col_x;
        let mut bar_button = |elements: &mut Vec<MenuElement>,
                              label: &str,
                              enabled: bool,
                              hovered_any: &mut bool|
         -> bool {
            let w = measure(label, fs) + 12.0 * gs;
            let h = common::push_button(
                elements, cursor, bx, bar_y, w, bar_h, gs, fs, label, enabled,
            );
            bx += w + gap;
            *hovered_any |= h;
            h && clicked && enabled
        };
        if bar_button(
            &mut elements,
            &filters_label,
            !groups.is_empty(),
            &mut hovered_any,
        ) {
            self.modrinth.filters_open = !self.modrinth.filters_open;
            // The panel has the keyboard now: Esc closes it.
            self.unfocus_current_field();
            self.focused_field = None;
        }
        if bar_button(&mut elements, &sort_label, true, &mut hovered_any) {
            self.modrinth.sort = self.modrinth.sort.next();
        }
        if bar_button(
            &mut elements,
            &version_label,
            !kind.is_server(),
            &mut hovered_any,
        ) {
            self.modrinth.toggle_version_filter();
        }
        let chip_h = 12.0 * gs;
        let chip_y = bar_y + (bar_h - chip_h) / 2.0;
        let mut removed = None;
        let mut cx_chip = bx + 2.0 * gs;
        let selected = self.modrinth.selected.clone();
        for (i, name) in selected.iter().enumerate() {
            let label = format!("{name} x");
            let w = measure(&label, fs) + 8.0 * gs;
            if cx_chip + w > col_x + col_w {
                // What doesn't fit is counted; the Filters panel shows all.
                let more = format!("+{}", selected.len() - i);
                widgets::text(&mut elements, cx_chip, chip_y + 2.0 * gs, fs, DIM, more);
                break;
            }
            let h = widgets::chip(
                &mut elements,
                cursor,
                [cx_chip, chip_y, w, chip_h],
                fs,
                &label,
                true,
            );
            hovered_any |= h;
            if h && clicked {
                removed = Some(name.clone());
            }
            cx_chip += w + gap;
        }
        if let Some(name) = removed {
            self.modrinth.toggle_category(&name);
        }
        let chips_bottom = bar_y + bar_h;

        // The list.
        let footer_h = common::BTN_H * gs + 13.0 * gs;
        let list_top = chips_bottom + 5.0 * gs;
        let list_bottom = sh - footer_h - fs - 6.0 * gs;
        let list_h = (list_bottom - list_top).max(0.0);
        let list_w = col_w - 8.0 * gs;
        widgets::panel(&mut elements, [col_x, list_top, list_w, list_h], gs);
        let item_h = 44.0 * gs;
        let item_gap = 2.0 * gs;
        let pitch = item_h + item_gap;
        let n = self.modrinth.results.len();
        let total_h = n as f32 * pitch + 2.0 * gs;
        let in_list = !self.modrinth.filters_open
            && common::hit_test(cursor, [col_x, list_top, list_w + 8.0 * gs, list_h]);
        self.glide_list(
            in_list,
            -input.scroll_delta * pitch / 2.0,
            (total_h - list_h).max(0.0),
        );
        let bar_x = col_x + list_w + 2.0 * gs;
        hovered_any |= self.drag_scrollbar(input, bar_x, list_top, list_h, total_h, gs, 32.0 * gs);

        elements.push(MenuElement::ScissorPush {
            x: col_x,
            y: list_top,
            w: list_w,
            h: list_h,
        });
        let scroll = self.scroll_offset;
        let mut opened = None;
        let mut toggled_addon: Option<(String, String, bool)> = None;
        let first = ((scroll / pitch) as usize).saturating_sub(1);
        let hits = self.modrinth.results.clone();
        for (i, hit) in hits.iter().enumerate().skip(first) {
            let ry = list_top + 1.0 * gs + i as f32 * pitch - scroll;
            if ry > list_bottom {
                break;
            }
            let rect = [col_x + gs, ry, list_w - 2.0 * gs, item_h];
            let over = in_list
                && common::hit_test(cursor, rect)
                && common::hit_test(cursor, [col_x, list_top, list_w, list_h]);
            if over {
                elements.push(MenuElement::Rect {
                    x: rect[0],
                    y: rect[1],
                    w: rect[2],
                    h: rect[3],
                    corner_radius: 0.0,
                    color: [1.0, 1.0, 1.0, 0.16],
                });
                hovered_any = true;
            }
            #[cfg(feature = "test-harness")]
            crate::ui::harness_buttons::note(&format!("Project: {}", hit.title), rect);
            // Eternal: a world server's add-on is added or removed right on
            // its row.
            let add_w = 44.0 * gs;
            let add_rect = [
                rect[0] + rect[2] - add_w - 4.0 * gs,
                ry + (item_h - 16.0 * gs) / 2.0,
                add_w,
                16.0 * gs,
            ];
            let on_add = kind.is_server() && over && common::hit_test(cursor, add_rect);
            if kind.is_server() {
                let added = self.addon_added(&hit.project_id);
                let label = if added { "Remove" } else { "Add" };
                let h = common::push_button(
                    &mut elements,
                    if over { cursor } else { (-1.0, -1.0) },
                    add_rect[0],
                    add_rect[1],
                    add_rect[2],
                    add_rect[3],
                    gs,
                    fs,
                    label,
                    true,
                );
                if h && clicked {
                    toggled_addon = Some((hit.project_id.clone(), hit.title.clone(), added));
                }
            }
            if over && clicked && !on_add {
                opened = Some(hit.clone());
            }
            let icon = 36.0 * gs;
            let (ix, iy) = (rect[0] + 4.0 * gs, ry + (item_h - icon) / 2.0);
            match hit.icon_url.as_deref() {
                Some(url) => {
                    // Only rows in view ask for their picture.
                    if matches!(
                        self.modrinth.image(url, widgets::icon_cell(gs)),
                        Some(Img::Ready(..))
                    ) {
                        elements.push(MenuElement::Favicon {
                            x: ix,
                            y: iy,
                            size: icon,
                            address: url.to_owned(),
                        });
                    } else {
                        elements.push(MenuElement::Rect {
                            x: ix,
                            y: iy,
                            w: icon,
                            h: icon,
                            corner_radius: 0.0,
                            color: [1.0, 1.0, 1.0, 0.08],
                        });
                    }
                }
                None => elements.push(MenuElement::Rect {
                    x: ix,
                    y: iy,
                    w: icon,
                    h: icon,
                    corner_radius: 0.0,
                    color: [1.0, 1.0, 1.0, 0.08],
                }),
            }
            let tx = ix + icon + 6.0 * gs;
            let badge = self
                .modrinth
                .installed_for_project(&hit.project_id)
                .map(|i| i.update.is_some());
            let badge_w = if kind.is_server() {
                48.0 * gs
            } else {
                badge.map_or(0.0, |_| 44.0 * gs)
            };
            let text_w = rect[0] + rect[2] - tx - 4.0 * gs - badge_w;
            let by = format!("by {}", hit.author);
            let title = widgets::fit(
                &hit.title,
                text_w - measure(&by, fs) - 6.0 * gs,
                fs,
                measure,
            );
            widgets::text(&mut elements, tx, ry + 4.0 * gs, fs, WHITE, title.clone());
            widgets::text(
                &mut elements,
                tx + measure(&title, fs) + 5.0 * gs,
                ry + 4.0 * gs,
                fs,
                DIM,
                by,
            );
            let desc = widgets::fit(&hit.description, text_w, fs, measure);
            widgets::text(
                &mut elements,
                tx,
                ry + 4.0 * gs + fs + 2.0 * gs,
                fs,
                GREY,
                desc,
            );
            let mut stats = format!(
                "{}  {} follows",
                widgets::downloads(hit.downloads),
                eternal_modrinth::api::short_count(hit.follows)
            );
            if !hit.categories.is_empty() {
                stats.push_str("  ");
                stats.push_str(
                    &hit.categories
                        .iter()
                        .take(3)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", "),
                );
            }
            let stats = widgets::fit(&stats, text_w, fs, measure);
            widgets::text(
                &mut elements,
                tx,
                ry + 4.0 * gs + 2.0 * (fs + 2.0 * gs),
                fs,
                DIM,
                stats,
            );
            if let Some(update) = badge {
                let (label, color) = if update {
                    ("Update", YELLOW)
                } else {
                    ("Installed", GREEN)
                };
                let bw = measure(label, fs) + 8.0 * gs;
                let bx = rect[0] + rect[2] - bw - 4.0 * gs;
                elements.push(MenuElement::Rect {
                    x: bx,
                    y: ry + 4.0 * gs,
                    w: bw,
                    h: fs + 4.0 * gs,
                    corner_radius: 0.0,
                    color: [0.0, 0.0, 0.0, 0.6],
                });
                widgets::text(
                    &mut elements,
                    bx + 4.0 * gs,
                    ry + 6.0 * gs,
                    fs,
                    color,
                    label,
                );
            }
        }
        // Empty and error states, inline.
        let note_y = list_top + 8.0 * gs;
        if n == 0 {
            if let Some(error) = self.modrinth.error.clone() {
                widgets::text(
                    &mut elements,
                    col_x + 6.0 * gs,
                    note_y,
                    fs,
                    RED,
                    widgets::fit(&error, list_w - 12.0 * gs, fs, measure),
                );
                let h = common::push_button(
                    &mut elements,
                    cursor,
                    cx - 40.0 * gs,
                    note_y + fs + 8.0 * gs,
                    80.0 * gs,
                    row_h,
                    gs,
                    fs,
                    "Retry",
                    true,
                );
                hovered_any |= h;
                if h && clicked {
                    self.modrinth.retry();
                }
            } else if self.modrinth.searching() {
                widgets::text(
                    &mut elements,
                    col_x + 6.0 * gs,
                    note_y,
                    fs,
                    GREY,
                    "Searching...",
                );
            } else {
                widgets::text(
                    &mut elements,
                    col_x + 6.0 * gs,
                    note_y,
                    fs,
                    GREY,
                    "Nothing matches.",
                );
            }
        } else {
            // Infinite scroll: more when the list's end is near.
            let end_in_view = scroll + list_h >= total_h - 3.0 * pitch;
            if end_in_view && self.modrinth.wants_more() {
                self.modrinth.load_more();
            }
            if self.modrinth.searching() {
                let ly = list_top + 1.0 * gs + n as f32 * pitch - scroll + 2.0 * gs;
                widgets::text(
                    &mut elements,
                    col_x + 6.0 * gs,
                    ly,
                    fs,
                    GREY,
                    "Loading more...",
                );
            } else if let Some(error) = self.modrinth.error.clone() {
                let ly = list_top + 1.0 * gs + n as f32 * pitch - scroll + 2.0 * gs;
                widgets::text(
                    &mut elements,
                    col_x + 6.0 * gs,
                    ly,
                    fs,
                    RED,
                    widgets::fit(&error, list_w - 12.0 * gs, fs, measure),
                );
            }
        }
        elements.push(MenuElement::ScissorPop);
        push_scrollbar(
            &mut elements,
            bar_x,
            list_top,
            list_h,
            total_h,
            self.scroll_offset,
            gs,
            32.0 * gs,
        );

        // Eternal: the Filters panel over the results: every category under
        // Modrinth's own group heading, chosen ones lit.
        if self.modrinth.filters_open {
            let rect = [col_x, list_top, col_w, list_h];
            elements.push(MenuElement::Rect {
                x: rect[0],
                y: rect[1],
                w: rect[2],
                h: rect[3],
                corner_radius: 0.0,
                color: [0.06, 0.06, 0.08, 0.97],
            });
            widgets::panel(&mut elements, rect, gs);
            hovered_any |= common::hit_test(cursor, rect);
            elements.push(MenuElement::ScissorPush {
                x: rect[0],
                y: rect[1],
                w: rect[2],
                h: rect[3],
            });
            let pad = 6.0 * gs;
            let mut y = list_top + pad;
            let mut toggled = None;
            for (header, names) in &groups {
                let mut heading = if header.is_empty() {
                    "Categories".to_owned()
                } else {
                    header.clone()
                };
                if let Some(first) = heading.get(..1) {
                    heading = first.to_uppercase() + &heading[1..];
                }
                widgets::text(&mut elements, col_x + pad, y, fs, GREY, heading);
                y += fs + 4.0 * gs;
                let mut x = col_x + pad;
                for name in names {
                    let w = measure(name, fs) + 8.0 * gs;
                    if x + w > col_x + col_w - pad {
                        x = col_x + pad;
                        y += chip_h + gap;
                    }
                    let on = self.modrinth.selected.contains(name);
                    let h = widgets::chip(&mut elements, cursor, [x, y, w, chip_h], fs, name, on);
                    if h && clicked {
                        toggled = Some(name.clone());
                    }
                    x += w + gap;
                }
                y += chip_h + 8.0 * gs;
            }
            elements.push(MenuElement::ScissorPop);
            if let Some(name) = toggled {
                self.modrinth.toggle_category(&name);
            }
            // A click outside the panel and its button closes it.
            if clicked
                && !common::hit_test(cursor, rect)
                && !common::hit_test(cursor, [col_x, bar_y, col_w, bar_h])
            {
                self.modrinth.filters_open = false;
            }
        }

        // The status line and the footer.
        let status_y = list_bottom + 3.0 * gs;
        if !self.modrinth.jobs.is_empty() {
            let line: Vec<String> = self
                .modrinth
                .jobs
                .iter()
                .map(|j| format!("{} {}%", j.label, (j.progress.fraction() * 100.0) as u32))
                .collect();
            widgets::text(
                &mut elements,
                col_x,
                status_y,
                fs,
                GREY,
                format!("Installing {}", line.join(", ")),
            );
        } else if let Some(status) = &self.modrinth.status {
            let color = if status.error { RED } else { GREEN };
            widgets::text(
                &mut elements,
                col_x,
                status_y,
                fs,
                color,
                widgets::fit(&status.text, col_w, fs, measure),
            );
        } else if let Some(status) = kind
            .is_server()
            .then(|| self.world_server_install_status())
            .flatten()
        {
            widgets::text(
                &mut elements,
                col_x,
                status_y,
                fs,
                GREY,
                widgets::fit(&status, col_w, fs, measure),
            );
        } else if self.modrinth.total > 0 {
            widgets::text(
                &mut elements,
                col_x,
                status_y,
                fs,
                DIM,
                format!(
                    "{} {}",
                    self.modrinth.total,
                    noun(kind, self.modrinth.total)
                ),
            );
        }
        let done_w = 150.0 * gs;
        let done_y = sh - footer_h + (footer_h - common::BTN_H * gs) / 2.0;
        let h = common::push_button(
            &mut elements,
            cursor,
            cx - done_w / 2.0,
            done_y,
            done_w,
            common::BTN_H * gs,
            gs,
            fs,
            "Done",
            true,
        );
        hovered_any |= h;
        if h && clicked {
            return self.leave_modrinth(key_bindings);
        }
        // Eternal: every update the check found, in one click.
        let updates = self.modrinth.update_count();
        if updates > 0 {
            let update_w = 100.0 * gs;
            let h = common::push_button(
                &mut elements,
                cursor,
                cx - done_w / 2.0 - gap - update_w,
                done_y,
                update_w,
                common::BTN_H * gs,
                gs,
                fs,
                &format!("Update All ({updates})"),
                true,
            );
            hovered_any |= h;
            if h && clicked {
                self.modrinth.update_all(&dir);
            }
        }

        if let Some((project, title, added)) = toggled_addon {
            self.toggle_addon(&project, &title, added);
        }
        if let Some(hit) = opened {
            self.modrinth.browse_scroll = self.scroll_offset;
            self.modrinth.open_project(&hit);
            self.scroll_offset = 0.0;
            self.set_screen(Screen::ModrinthProject, key_bindings);
        }

        MainMenuResult {
            elements,
            action: MenuAction::None,
            cursor_pointer: hovered_any,
            clicked_button: false,
        }
    }

    pub fn leave_modrinth(&mut self, key_bindings: &KeyBindings) -> MainMenuResult {
        self.modrinth.leave();
        // Eternal: back to the world's server settings, saved.
        if self.modrinth.kind().is_server() {
            self.leave_server_subpage(key_bindings);
            return crate::ui::menu::helpers::empty_result();
        }
        let back = self.modrinth_back_screen();
        self.set_screen(back, key_bindings);
        crate::ui::menu::helpers::empty_result()
    }
}

/// Eternal: what the results are called in the count under the list.
fn noun(kind: Kind, n: u32) -> &'static str {
    match (kind, n == 1) {
        (Kind::ResourcePack | Kind::Shader, true) => "pack",
        (Kind::ResourcePack | Kind::Shader, false) => "packs",
        (Kind::ServerMod, true) => "mod",
        (Kind::ServerMod, false) => "mods",
        (Kind::ServerPlugin, true) => "plugin",
        (Kind::ServerPlugin, false) => "plugins",
    }
}
