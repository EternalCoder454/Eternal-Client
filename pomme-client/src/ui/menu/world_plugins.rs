//! Eternal: the Plugins page of Create World, and the read-only list in Edit
//! World. A server plugin reshapes this world's terrain, runs only in this
//! world's integrated server, and is gone when the world closes: joining a
//! multiplayer server never loads one.

use super::worlds::CreateTab;
use super::*;

const OPTION_W: f32 = 210.0;
const HALF_OPTION_W: f32 = 150.0;
const SWITCH_W: f32 = 44.0;

/// The most characters of a plugin's description one row shows.
const DESCRIPTION_CHARS: usize = 78;

fn short(text: &str) -> String {
    if text.chars().count() <= DESCRIPTION_CHARS {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(DESCRIPTION_CHARS - 3).collect();
    out.push_str("...");
    out
}

impl MainMenu {
    /// Reads `server_plugins` for a new Create World screen.
    pub(super) fn scan_server_plugins(
        &self,
    ) -> Vec<eternal_server_plugin_api::manifest::Installed> {
        self.saves_dir
            .parent()
            .map(|game_dir| {
                eternal_server_plugin_api::manifest::discover(
                    &crate::server_plugins::server_plugins_dir(game_dir),
                )
            })
            .unwrap_or_default()
    }

    /// The plugins ticked on the Create World page, as a world stores them.
    pub(super) fn chosen_server_plugins(
        &self,
    ) -> Vec<eternal_server_plugin_api::manifest::PluginRef> {
        self.create
            .installed
            .iter()
            .filter(|p| self.create.plugins.contains(&p.manifest.id))
            .map(|p| p.manifest.reference())
            .collect()
    }

    /// The Plugins page body, from `y` down. Returns nothing; clicks change
    /// `create.plugins` or leave the page.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn build_create_plugins_page(
        &mut self,
        elements: &mut Vec<MenuElement>,
        any_hovered: &mut bool,
        input: &MenuInput,
        cx: f32,
        mut y: f32,
        gs: f32,
    ) {
        let fs = common::FONT_SIZE * gs;
        let btn_h = common::BTN_H * gs;
        let cursor = input.cursor;
        let clicked = input.clicked;
        let width = (OPTION_W + HALF_OPTION_W) * gs;
        let left = cx - width / 2.0;
        let switch_w = SWITCH_W * gs;

        let line = |elements: &mut Vec<MenuElement>, y: &mut f32, text: &str, color| {
            elements.push(MenuElement::Text {
                x: left,
                y: *y,
                text: text.into(),
                scale: fs,
                color,
                centered: false,
            });
            *y += fs + 3.0 * gs;
        };
        line(elements, &mut y, "Server plugins for this world", WHITE);
        line(
            elements,
            &mut y,
            "They shape the terrain and run only in this world. Multiplayer is unaffected.",
            COL_DIM,
        );
        y += 6.0 * gs;

        if self.create.installed.is_empty() {
            line(elements, &mut y, "No server plugins installed.", WHITE);
            line(
                elements,
                &mut y,
                "Put each in its own folder under server_plugins in the game folder.",
                COL_DIM,
            );
            y += 6.0 * gs;
            if push_button(
                elements,
                any_hovered,
                cursor,
                cx - width / 4.0,
                y,
                width / 2.0,
                btn_h,
                gs,
                "Open Server Plugins Folder",
                true,
            ) && clicked
                && let Some(dir) = self.saves_dir.parent()
            {
                let folder = crate::server_plugins::server_plugins_dir(dir);
                let _ = std::fs::create_dir_all(&folder);
                let _ = open::that_detached(folder);
            }
        }

        let installed = self.create.installed.clone();
        for plugin in &installed {
            let manifest = &plugin.manifest;
            let on = self.create.plugins.contains(&manifest.id);
            elements.push(MenuElement::Text {
                x: left,
                y: y + (btn_h - fs) / 2.0,
                text: format!("{} {}", manifest.name, manifest.version).into(),
                scale: fs,
                color: WHITE,
                centered: false,
            });
            if push_button(
                elements,
                any_hovered,
                cursor,
                left + width - switch_w,
                y,
                switch_w,
                btn_h,
                gs,
                if on { "ON" } else { "OFF" },
                true,
            ) && clicked
            {
                if on {
                    self.create.plugins.retain(|id| id != &manifest.id);
                } else {
                    self.create.plugins.push(manifest.id.clone());
                }
            }
            y += btn_h + 1.0 * gs;
            if !manifest.description.is_empty() {
                line(elements, &mut y, &short(&manifest.description), COL_DIM);
            }
            y += 4.0 * gs;
        }

        // Back to the More tab it was opened from.
        y += 6.0 * gs;
        if push_button(
            elements,
            any_hovered,
            cursor,
            cx - width / 4.0,
            y,
            width / 2.0,
            btn_h,
            gs,
            "Done",
            true,
        ) && clicked
        {
            self.create.tab = CreateTab::More;
        }
    }

    /// Edit World's read-only line about a world's plugins, drawn at `y`.
    /// Returns the height used.
    pub(super) fn push_edit_world_plugins(
        &self,
        elements: &mut Vec<MenuElement>,
        folder: &str,
        cx: f32,
        y: f32,
        gs: f32,
    ) {
        let Some(world) = self.world_list.get(folder) else {
            return;
        };
        if world.server_plugins.is_empty() {
            return;
        }
        let fs = common::FONT_SIZE * gs;
        let names = world
            .server_plugins
            .iter()
            .map(|p| format!("{} {}", p.id, p.version))
            .collect::<Vec<_>>()
            .join(", ");
        for (i, (text, color)) in [
            (format!("Server plugins: {names}"), WHITE),
            (
                "Fixed at creation: changing them later would reshape new terrain.".to_owned(),
                COL_DIM,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            elements.push(MenuElement::Text {
                x: cx,
                y: y + i as f32 * (fs + 3.0 * gs),
                text: text.into(),
                scale: fs,
                color,
                centered: true,
            });
        }
    }
}
