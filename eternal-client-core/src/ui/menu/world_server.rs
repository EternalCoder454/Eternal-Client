//! Eternal: which server runs a singleplayer world (Fabric, Paper, SteelMC,
//! Pumpkin), its game version, Java arguments, server-side add-ons from
//! Modrinth, and its config files. Shown as Create World's Server tab and
//! as Edit World's Server Settings; add-ons and configs have their own
//! screens.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eternal_localserver::world::{WorldServer, editable_files, server_dir};
use eternal_localserver::{ServerKind, catalog, offered, sort_versions};

use super::*;
use crate::ui::text_edit::{MultilineField, SystemClipboard};

const PANEL_W: f32 = 310.0;
/// Add-on rows per page.
const ADDON_ROWS: usize = 8;
/// Config files per page.
const FILE_ROWS: usize = 9;
const LINE_H: f32 = 10.0;
const TEXT_PAD: f32 = 4.0;
/// The largest config file the editor opens.
const MAX_CONFIG_BYTES: usize = 512 * 1024;

type Slot<T> = Arc<Mutex<Option<T>>>;

/// One page of add-on search results, or why there isn't one.
#[derive(Default)]
struct Search {
    key: Option<(ServerKind, String, String, u32)>,
    result: Slot<Result<Vec<eternal_modrinth::api::Hit>, String>>,
}

struct ConfigEdit {
    path: PathBuf,
    field: MultilineField,
    original: String,
}

/// The state behind the server pages.
#[derive(Default)]
pub struct WorldServerUi {
    /// The world being edited; `None` while it's being created.
    pub folder: Option<String>,
    pub server: WorldServer,
    versions: Vec<(ServerKind, Slot<Result<Vec<String>, String>>)>,
    search: Search,
    page: u32,
    /// Add-ons picked while creating, installed once the world exists.
    pub queued: Vec<(String, String)>,
    /// What background installs are doing, newest last.
    installs: Arc<Mutex<Vec<String>>>,
    files: Vec<PathBuf>,
    file_page: usize,
    editing: Option<ConfigEdit>,
    /// Where the add-on and config screens go back to.
    pub(super) back: Option<Screen>,
}

impl WorldServerUi {
    /// For a new world.
    pub fn for_new_world() -> Self {
        Self::default()
    }

    /// For an existing world.
    pub fn for_world(folder: &str, dir: &Path) -> Self {
        Self {
            folder: Some(folder.to_owned()),
            server: WorldServer::load(dir),
            ..Self::default()
        }
    }

    /// The versions offered for `kind` (newest first), fetched once in the
    /// background; `None` while loading.
    fn versions(&mut self, kind: ServerKind) -> Option<Result<Vec<String>, String>> {
        if kind == ServerKind::Steel {
            return Some(Ok(vec![
                eternal_localserver::world::STEEL_VERSION.to_owned(),
            ]));
        }
        let slot = match self.versions.iter().find(|(k, _)| *k == kind) {
            Some((_, slot)) => slot.clone(),
            None => {
                let slot: Slot<_> = Arc::default();
                let out = slot.clone();
                std::thread::spawn(move || {
                    let result = catalog::versions(kind).map(|mut v| {
                        v.retain(|v| v == "latest" || offered(v));
                        sort_versions(&mut v);
                        v
                    });
                    *out.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(result);
                });
                self.versions.push((kind, slot.clone()));
                slot
            }
        };
        slot.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn set_kind(&mut self, kind: ServerKind) {
        self.server.kind = kind;
        if kind == ServerKind::Steel {
            self.server.version = eternal_localserver::world::STEEL_VERSION.to_owned();
        } else if kind == ServerKind::Pumpkin {
            self.server.version = "latest".to_owned();
        } else if self.server.version == "latest" {
            self.server.version = eternal_localserver::world::STEEL_VERSION.to_owned();
        }
        self.search = Search::default();
        self.page = 0;
    }

    fn addon_word(&self) -> &'static str {
        match self.server.kind {
            ServerKind::Paper => "Plugins",
            _ => "Mods",
        }
    }

    fn install_status(&self) -> Option<String> {
        self.installs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .last()
            .cloned()
    }
}

/// Starts installing `addons` into `dir`'s server in the background,
/// recording each in its `eternal-server.json`.
fn install_in_background(
    dir: PathBuf,
    addons: Vec<(String, String)>,
    status: Arc<Mutex<Vec<String>>>,
) {
    if addons.is_empty() {
        return;
    }
    // Marked before the thread starts, so a world played straight away
    // already waits for it.
    let guard = crate::local_server::installing(&dir);
    std::thread::spawn(move || {
        let _guard = guard;
        for (project, title) in addons {
            status
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(format!("Installing {title}..."));
            let mut world = WorldServer::load(&dir);
            let progress = Arc::new(eternal_modrinth::install::Progress::default());
            let message = match eternal_localserver::addons::install(
                &mut world, &dir, &project, &title, &progress,
            )
            .and_then(|()| world.save(&dir))
            {
                Ok(()) => format!("Installed {title}"),
                Err(e) => {
                    tracing::warn!("Installing {title}: {e}");
                    format!("{title}: {e}")
                }
            };
            status
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(message);
        }
    });
}

impl MainMenu {
    /// Edit World's Server Settings.
    pub fn open_world_server(&mut self, folder: String, key_bindings: &KeyBindings) {
        let dir = self.saves_dir.join(&folder);
        self.world_server = WorldServerUi::for_world(&folder, &dir);
        let args = self.world_server.server.java_args.clone();
        self.java_args.set_value(&args, f32::MAX, &|_| 0.0);
        self.set_screen(Screen::WorldServer(folder), key_bindings);
    }

    /// Writes an edited world's server settings.
    fn save_world_server(&mut self) {
        if let Some(folder) = &self.world_server.folder {
            let dir = self.saves_dir.join(folder);
            if let Err(e) = self.world_server.server.save(&dir) {
                tracing::error!("Saving the world's server settings: {e}");
                self.world_list_error =
                    Some(("Failed to access world".into(), std::time::Instant::now()));
            }
        }
    }

    /// After Create World made `folder`: its server settings, and the
    /// add-ons picked for it.
    pub fn finish_new_world_server(&mut self, folder: &str) {
        let dir = self.saves_dir.join(folder);
        self.world_server.server.java_args = self.java_args.value().trim().to_owned();
        if let Err(e) = self.world_server.server.save(&dir) {
            tracing::error!("Saving the new world's server settings: {e}");
            self.world_list_error =
                Some(("Failed to access world".into(), std::time::Instant::now()));
        }
        let queued = std::mem::take(&mut self.world_server.queued);
        install_in_background(dir, queued, self.world_server.installs.clone());
    }

    /// The server choice, version, Java arguments and the buttons to the
    /// add-on and config pages, from `y`. Shared by Create World's tab and
    /// Edit World's page.
    #[allow(clippy::too_many_arguments)]
    pub fn build_world_server_body(
        &mut self,
        elements: &mut Vec<MenuElement>,
        any_hovered: &mut bool,
        input: &MenuInput,
        cx: f32,
        mut y: f32,
        gs: f32,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
        back: Screen,
        key_bindings: &KeyBindings,
    ) -> f32 {
        let fs = common::FONT_SIZE * gs;
        let btn_h = common::BTN_H * gs;
        let gap = 6.0 * gs;
        let w = PANEL_W * gs;
        let x = cx - w / 2.0;
        let cursor = input.cursor;
        let clicked = input.clicked;
        let half = (w - gap) / 2.0;
        let kind = self.world_server.server.kind;

        if push_button(
            elements,
            any_hovered,
            cursor,
            x,
            y,
            half,
            btn_h,
            gs,
            &format!("Server: {}", kind.label()),
            true,
        ) && clicked
        {
            self.world_server.set_kind(kind.next());
        }
        let kind = self.world_server.server.kind;
        // The version: cycles through what this server offers from 26.3 on.
        let versions = self.world_server.versions(kind);
        let current = self.world_server.server.version.clone();
        let (label, enabled) = match &versions {
            None => ("Version: loading...".to_owned(), false),
            Some(Err(_)) => (format!("Version: {current}"), false),
            Some(Ok(list)) if list.len() <= 1 => (format!("Version: {current}"), false),
            Some(Ok(_)) => (format!("Version: {current}"), true),
        };
        if push_button(
            elements,
            any_hovered,
            cursor,
            x + half + gap,
            y,
            half,
            btn_h,
            gs,
            &label,
            enabled,
        ) && clicked
            && let Some(Ok(list)) = &versions
        {
            let i = list.iter().position(|v| *v == current);
            let next = match i {
                Some(i) => list[(i + 1) % list.len()].clone(),
                None => list[0].clone(),
            };
            self.world_server.server.version = next;
            self.world_server.search = Search::default();
        }
        y += btn_h + 3.0 * gs;
        let note = match (kind, &versions) {
            (_, Some(Err(e))) => format!("Couldn't list versions: {e}"),
            (ServerKind::Fabric, _) => "Vanilla gameplay with server-side Fabric mods.".to_owned(),
            (ServerKind::Paper, _) => "Fast vanilla-like server with Paper plugins.".to_owned(),
            (ServerKind::Pumpkin, _) => {
                "A server written in Rust; early, many features missing.".to_owned()
            }
            (ServerKind::Steel, _) => {
                "Built in, no download; survival features are incomplete.".to_owned()
            }
        };
        elements.push(MenuElement::Text {
            x: cx,
            y,
            text: note,
            scale: fs,
            color: COL_DIM,
            centered: true,
        });
        y += fs + gap;

        if kind.needs_java() {
            elements.push(MenuElement::Text {
                x,
                y,
                text: "Java Arguments".into(),
                scale: fs,
                color: COL_DIM,
                centered: false,
            });
            y += fs + 3.0 * gs;
            let field_h = FIELD_H * gs;
            self.text_field(
                elements,
                TextTarget::JavaArgs,
                0,
                input,
                x,
                y,
                w,
                field_h,
                fs,
                gs,
                text_width_fn,
            );
            self.world_server.server.java_args = self.java_args.value().trim().to_owned();
            y += field_h + gap;
        }

        let word = self.world_server.addon_word();
        let count = self.world_server.server.addons.len() + self.world_server.queued.len();
        let addons_label = if count == 0 {
            format!("{word}...")
        } else {
            format!("{word} ({count})...")
        };
        let has_addons = kind.modrinth().is_some();
        if push_button(
            elements,
            any_hovered,
            cursor,
            x,
            y,
            half,
            btn_h,
            gs,
            &addons_label,
            has_addons,
        ) && clicked
        {
            self.world_server.back = Some(back.clone_screen());
            self.world_server.page = 0;
            // Eternal: the same Modrinth browser as resource and shader
            // packs, filtered to this server's loader and version.
            let browser_kind = if kind == ServerKind::Fabric {
                eternal_modrinth::api::Kind::ServerMod
            } else {
                eternal_modrinth::api::Kind::ServerPlugin
            };
            let version = self.world_server.server.version.clone();
            self.open_modrinth(browser_kind, key_bindings);
            self.modrinth.game_version = Some(version);
        }
        let configs_dir = self
            .world_server
            .folder
            .as_ref()
            .map(|f| server_dir(&self.saves_dir.join(f)));
        let has_configs = kind.downloaded() && configs_dir.as_ref().is_some_and(|d| d.is_dir());
        if push_button(
            elements,
            any_hovered,
            cursor,
            x + half + gap,
            y,
            half,
            btn_h,
            gs,
            "Edit Configs...",
            has_configs,
        ) && clicked
            && let Some(folder) = self.world_server.folder.clone()
        {
            self.world_server.files = editable_files(&self.saves_dir.join(&folder));
            self.world_server.file_page = 0;
            self.world_server.editing = None;
            self.world_server.back = Some(back);
            self.set_screen(Screen::WorldConfigs, key_bindings);
        }
        y += btn_h + 3.0 * gs;
        if kind.downloaded() && !has_configs {
            elements.push(MenuElement::Text {
                x: cx,
                y,
                text: if self.world_server.folder.is_some() {
                    "Configs appear after the world's first start.".into()
                } else {
                    "The server downloads the first time the world opens.".into()
                },
                scale: fs,
                color: COL_DIM,
                centered: true,
            });
            y += fs + 3.0 * gs;
        }
        if let Some(status) = self.world_server.install_status() {
            elements.push(MenuElement::Text {
                x: cx,
                y,
                text: status,
                scale: fs,
                color: COL_DIM,
                centered: true,
            });
            y += fs + 3.0 * gs;
        }
        y
    }

    /// Edit World's Server Settings page.
    pub fn build_world_server(
        &mut self,
        screen_w: f32,
        screen_h: f32,
        input: &MenuInput,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let Some(folder) = self.world_server.folder.clone() else {
            return empty_result();
        };
        let gs = self.gui_scale(screen_w, screen_h);
        let fs = common::FONT_SIZE * gs;
        let btn_h = common::BTN_H * gs;
        let cx = common::gui_half_width(screen_w, gs);
        let mut elements = vec![MenuElement::BlurBackground];
        let mut any_hovered = false;
        if input.escape {
            self.save_world_server();
            self.open_edit_world_again(folder, key_bindings);
            return empty_result();
        }
        elements.push(MenuElement::Text {
            x: cx,
            y: 15.0 * gs,
            text: "Server Settings".into(),
            scale: fs,
            color: WHITE,
            centered: true,
        });
        let y = self.build_world_server_body(
            &mut elements,
            &mut any_hovered,
            input,
            cx,
            40.0 * gs,
            gs,
            text_width_fn,
            Screen::WorldServer(folder.clone()),
            key_bindings,
        );
        let y = y + 10.0 * gs;
        if push_button(
            &mut elements,
            &mut any_hovered,
            input.cursor,
            cx - 75.0 * gs,
            y.max(screen_h - 30.0 * gs).min(screen_h - btn_h - 4.0 * gs),
            150.0 * gs,
            btn_h,
            gs,
            "Done",
            true,
        ) && input.clicked
        {
            self.save_world_server();
            self.open_edit_world_again(folder, key_bindings);
        }
        MainMenuResult {
            elements,
            action: MenuAction::None,
            cursor_pointer: any_hovered,
            clicked_button: input.clicked && any_hovered,
        }
    }

    fn open_edit_world_again(&mut self, folder: String, key_bindings: &KeyBindings) {
        let name = self.world_display_name(&folder);
        self.set_screen(Screen::EditWorld(folder), key_bindings);
        self.world_name.set_value(&name, f32::MAX, &|_| 0.0);
    }

    pub(super) fn leave_server_subpage(&mut self, key_bindings: &KeyBindings) {
        self.save_world_server();
        let back = self.world_server.back.take().unwrap_or(Screen::CreateWorld);
        self.set_screen(back, key_bindings);
    }

    /// The Modrinth add-on picker: search, results, and what's installed.
    pub fn build_world_addons(
        &mut self,
        screen_w: f32,
        screen_h: f32,
        input: &MenuInput,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let gs = self.gui_scale(screen_w, screen_h);
        let fs = common::FONT_SIZE * gs;
        let btn_h = common::BTN_H * gs;
        let field_h = FIELD_H * gs;
        let cx = common::gui_half_width(screen_w, gs);
        let w = (PANEL_W + 60.0) * gs;
        let x = cx - w / 2.0;
        let cursor = input.cursor;
        let clicked = input.clicked;
        let mut elements = vec![MenuElement::BlurBackground];
        let mut any_hovered = false;
        if input.escape {
            self.leave_server_subpage(key_bindings);
            return empty_result();
        }
        let kind = self.world_server.server.kind;
        let version = self.world_server.server.version.clone();
        let word = self.world_server.addon_word();
        elements.push(MenuElement::Text {
            x: cx,
            y: 8.0 * gs,
            text: format!("{word} for {} {version}", kind.label()),
            scale: fs,
            color: WHITE,
            centered: true,
        });
        elements.push(MenuElement::Text {
            x: cx,
            y: 8.0 * gs + fs + 2.0 * gs,
            text: if kind == ServerKind::Fabric {
                "Server-side mods only: Eternal Client runs no client mods.".into()
            } else {
                "Paper plugins run on the server only.".into()
            },
            scale: fs,
            color: COL_DIM,
            centered: true,
        });
        let mut y = 8.0 * gs + 2.0 * fs + 8.0 * gs;
        self.text_field(
            &mut elements,
            TextTarget::AddonSearch,
            0,
            input,
            x,
            y,
            w,
            field_h,
            fs,
            gs,
            text_width_fn,
        );
        y += field_h + 6.0 * gs;

        // Search when the query, version or page changes.
        let query = self.addon_search.value().trim().to_owned();
        let key = (kind, version.clone(), query.clone(), self.world_server.page);
        if self.world_server.search.key.as_ref() != Some(&key) {
            let slot: Slot<_> = Arc::default();
            let out = slot.clone();
            // Eternal: pages step by the rows shown; a search brings back more
            // than fit, and the rest were skipped by the next page.
            let offset = self.world_server.page * ADDON_ROWS as u32;
            let (k, v, q) = (kind, version.clone(), query.clone());
            std::thread::spawn(move || {
                let result = eternal_localserver::addons::search(k, &v, &q, offset);
                *out.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(result);
            });
            self.world_server.search = Search {
                key: Some(key),
                result: slot,
            };
        }
        let result = self
            .world_server
            .search
            .result
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let row_h = btn_h + 2.0 * gs;
        let add_w = 60.0 * gs;
        // More results past this page's rows: Next has somewhere to go.
        let more = matches!(&result, Some(Ok(hits)) if hits.len() > ADDON_ROWS);
        match result {
            None => {
                elements.push(MenuElement::Text {
                    x: cx,
                    y,
                    text: "Searching Modrinth...".into(),
                    scale: fs,
                    color: COL_DIM,
                    centered: true,
                });
            }
            Some(Err(e)) => {
                elements.push(MenuElement::Text {
                    x: cx,
                    y,
                    text: e,
                    scale: fs,
                    color: COL_DIM,
                    centered: true,
                });
            }
            Some(Ok(hits)) if hits.is_empty() => {
                elements.push(MenuElement::Text {
                    x: cx,
                    y,
                    text: format!("No {} found.", word.to_lowercase()),
                    scale: fs,
                    color: COL_DIM,
                    centered: true,
                });
            }
            Some(Ok(hits)) => {
                for hit in hits.iter().take(ADDON_ROWS) {
                    let installed = self
                        .world_server
                        .server
                        .addons
                        .iter()
                        .any(|a| a.project_id == hit.project_id)
                        || self
                            .world_server
                            .queued
                            .iter()
                            .any(|(p, _)| *p == hit.project_id);
                    // Eternal: cut at the Add button by width, not by a
                    // character count (wide letters overran it).
                    let room = w - add_w - 6.0 * gs;
                    let tw = |t: &str| text_width_fn(t, fs);
                    elements.push(MenuElement::Text {
                        x,
                        y: y + 1.0 * gs,
                        text: clip(&format!("{}  by {}", hit.title, hit.author), room, &tw),
                        scale: fs,
                        color: WHITE,
                        centered: false,
                    });
                    elements.push(MenuElement::Text {
                        x,
                        y: y + fs + 3.0 * gs,
                        text: clip(&hit.description, room, &tw),
                        scale: fs,
                        color: COL_DIM,
                        centered: false,
                    });
                    if push_button(
                        &mut elements,
                        &mut any_hovered,
                        cursor,
                        x + w - add_w,
                        y,
                        add_w,
                        btn_h,
                        gs,
                        if installed { "Remove" } else { "Add" },
                        true,
                    ) && clicked
                    {
                        self.toggle_addon(&hit.project_id, &hit.title, installed);
                    }
                    y += row_h.max(2.0 * fs + 6.0 * gs);
                }
            }
        }

        // Pages, status and Done along the bottom.
        let bottom = screen_h - btn_h - 6.0 * gs;
        if let Some(status) = self.world_server.install_status() {
            elements.push(MenuElement::Text {
                x: cx,
                y: bottom - fs - 4.0 * gs,
                text: status,
                scale: fs,
                color: COL_DIM,
                centered: true,
            });
        }
        let small = 60.0 * gs;
        if push_button(
            &mut elements,
            &mut any_hovered,
            cursor,
            x,
            bottom,
            small,
            btn_h,
            gs,
            "< Prev",
            self.world_server.page > 0,
        ) && clicked
        {
            self.world_server.page -= 1;
        }
        if push_button(
            &mut elements,
            &mut any_hovered,
            cursor,
            x + w - small,
            bottom,
            small,
            btn_h,
            gs,
            "Next >",
            more,
        ) && clicked
        {
            self.world_server.page += 1;
        }
        if push_button(
            &mut elements,
            &mut any_hovered,
            cursor,
            cx - 50.0 * gs,
            bottom,
            100.0 * gs,
            btn_h,
            gs,
            "Done",
            true,
        ) && clicked
        {
            self.leave_server_subpage(key_bindings);
        }
        MainMenuResult {
            elements,
            action: MenuAction::None,
            cursor_pointer: any_hovered,
            clicked_button: clicked && any_hovered,
        }
    }

    /// Eternal: whether the world's server has `project` (or a new world
    /// has it picked).
    /// Eternal: how the world's add-on installs are going, for the
    /// Modrinth browser's status line.
    pub(super) fn world_server_install_status(&self) -> Option<String> {
        self.world_server.install_status()
    }

    pub(super) fn addon_added(&self, project: &str) -> bool {
        let ui = &self.world_server;
        ui.server.addons.iter().any(|a| a.project_id == project)
            || ui.queued.iter().any(|(p, _)| p == project)
    }

    pub(super) fn toggle_addon(&mut self, project: &str, title: &str, installed: bool) {
        let ui = &mut self.world_server;
        match (&ui.folder, installed) {
            // A new world: picked now, installed once it exists.
            (None, false) => ui.queued.push((project.to_owned(), title.to_owned())),
            (None, true) => ui.queued.retain(|(p, _)| p != project),
            (Some(folder), false) => {
                let dir = self.saves_dir.join(folder);
                // Saved first, so the install's own load sees this world's
                // server and version.
                if let Err(e) = ui.server.save(&dir) {
                    tracing::error!("Saving the world's server settings: {e}");
                }
                let status = ui.installs.clone();
                let project = project.to_owned();
                let title = title.to_owned();
                // The record shows at once; the install fills in its file.
                ui.server.add(eternal_localserver::world::Addon {
                    project_id: project.clone(),
                    version_id: String::new(),
                    title: title.clone(),
                    file_name: String::new(),
                });
                install_in_background(dir, vec![(project, title)], status);
            }
            (Some(folder), true) => {
                let dir = self.saves_dir.join(folder);
                let mut world = WorldServer::load(&dir);
                eternal_localserver::addons::remove(&mut world, &dir, project);
                let _ = world.save(&dir);
                ui.server.addons.retain(|a| a.project_id != project);
            }
        }
    }

    /// The config files, and the editor for the one picked.
    pub fn build_world_configs(
        &mut self,
        screen_w: f32,
        screen_h: f32,
        input: &MenuInput,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let gs = self.gui_scale(screen_w, screen_h);
        let fs = common::FONT_SIZE * gs;
        let btn_h = common::BTN_H * gs;
        let cx = common::gui_half_width(screen_w, gs);
        let cursor = input.cursor;
        let clicked = input.clicked;
        let mut elements = vec![MenuElement::BlurBackground];
        let mut any_hovered = false;
        let base = self
            .world_server
            .folder
            .as_ref()
            .map(|f| server_dir(&self.saves_dir.join(f)))
            .unwrap_or_default();

        if self.world_server.editing.is_some() {
            return self.build_config_editor(screen_w, screen_h, input, text_width_fn, &base);
        }
        if input.escape {
            self.leave_server_subpage(key_bindings);
            return empty_result();
        }
        elements.push(MenuElement::Text {
            x: cx,
            y: 15.0 * gs,
            text: "Server Configs".into(),
            scale: fs,
            color: WHITE,
            centered: true,
        });
        let w = PANEL_W * gs;
        let x = cx - w / 2.0;
        let mut y = 34.0 * gs;
        if self.world_server.files.is_empty() {
            elements.push(MenuElement::Text {
                x: cx,
                y,
                text: "No config files yet: start the world once.".into(),
                scale: fs,
                color: COL_DIM,
                centered: true,
            });
        }
        let pages = self.world_server.files.len().div_ceil(FILE_ROWS).max(1);
        let page = self.world_server.file_page.min(pages - 1);
        let files: Vec<PathBuf> = self
            .world_server
            .files
            .iter()
            .skip(page * FILE_ROWS)
            .take(FILE_ROWS)
            .cloned()
            .collect();
        for path in files {
            let name = path
                .strip_prefix(&base)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            if push_button(
                &mut elements,
                &mut any_hovered,
                cursor,
                x,
                y,
                w,
                btn_h,
                gs,
                &clip(&name, w - 8.0 * gs, &|t: &str| text_width_fn(t, fs)),
                true,
            ) && clicked
            {
                self.open_config(&path, gs, fs, text_width_fn);
            }
            y += btn_h + 2.0 * gs;
        }
        let bottom = screen_h - btn_h - 6.0 * gs;
        let small = 60.0 * gs;
        if push_button(
            &mut elements,
            &mut any_hovered,
            cursor,
            x,
            bottom,
            small,
            btn_h,
            gs,
            "< Prev",
            page > 0,
        ) && clicked
        {
            self.world_server.file_page = page - 1;
        }
        if push_button(
            &mut elements,
            &mut any_hovered,
            cursor,
            x + w - small,
            bottom,
            small,
            btn_h,
            gs,
            "Next >",
            page + 1 < pages,
        ) && clicked
        {
            self.world_server.file_page = page + 1;
        }
        if push_button(
            &mut elements,
            &mut any_hovered,
            cursor,
            cx - 50.0 * gs,
            bottom,
            100.0 * gs,
            btn_h,
            gs,
            "Done",
            true,
        ) && clicked
        {
            self.leave_server_subpage(key_bindings);
        }
        MainMenuResult {
            elements,
            action: MenuAction::None,
            cursor_pointer: any_hovered,
            clicked_button: clicked && any_hovered,
        }
    }

    fn open_config(
        &mut self,
        path: &Path,
        gs: f32,
        fs: f32,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
    ) {
        let text = match std::fs::read(path) {
            Ok(bytes) if bytes.len() <= MAX_CONFIG_BYTES => String::from_utf8_lossy(&bytes)
                .replace("\r\n", "\n")
                .replace('\t', "    "),
            Ok(_) => {
                self.world_server
                    .installs
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push("That file is too large to edit here.".into());
                return;
            }
            Err(e) => {
                self.world_server
                    .installs
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("{e}"));
                return;
            }
        };
        let wf = |s: &str| text_width_fn(s, fs);
        let mut field = MultilineField::new(MAX_CONFIG_BYTES, None);
        field.set_width(f32::MAX / 4.0, &wf);
        field.set_value(&text, &wf);
        field.seek_cursor_to(0);
        field.set_focused(true);
        let _ = gs;
        self.world_server.editing = Some(ConfigEdit {
            path: path.to_path_buf(),
            field,
            original: text,
        });
    }

    fn build_config_editor(
        &mut self,
        screen_w: f32,
        screen_h: f32,
        input: &MenuInput,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
        base: &Path,
    ) -> MainMenuResult {
        let gs = self.gui_scale(screen_w, screen_h);
        let fs = common::FONT_SIZE * gs;
        let btn_h = common::BTN_H * gs;
        let cx = common::gui_half_width(screen_w, gs);
        let cursor = input.cursor;
        let clicked = input.clicked;
        let mut elements = vec![MenuElement::BlurBackground];
        let mut any_hovered = false;
        let Some(edit) = self.world_server.editing.as_mut() else {
            return empty_result();
        };
        let wf = |s: &str| text_width_fn(s, fs);
        let line_h = LINE_H * gs;
        let pad = TEXT_PAD * gs;
        let box_x = 10.0 * gs;
        let box_y = 26.0 * gs;
        let box_w = screen_w - 20.0 * gs;
        let box_h = (screen_h - box_y - btn_h - 12.0 * gs).max(line_h * 3.0);

        let name = edit
            .path
            .strip_prefix(base)
            .unwrap_or(&edit.path)
            .to_string_lossy()
            .replace('\\', "/");
        let dirty = edit.field.value() != edit.original;
        elements.push(MenuElement::Text {
            x: cx,
            y: 8.0 * gs,
            text: format!("{name}{}", if dirty { " *" } else { "" }),
            scale: fs,
            color: WHITE,
            centered: true,
        });

        // Keys and typing go to the file; Escape leaves without saving.
        let mut escape = input.escape;
        let mut clipboard = SystemClipboard;
        for event in &input.events {
            match event {
                crate::ui::text_edit::TextInputEvent::Key {
                    code: winit::keyboard::KeyCode::Escape,
                    ..
                } => escape = true,
                crate::ui::text_edit::TextInputEvent::Key {
                    code: winit::keyboard::KeyCode::Tab,
                    ..
                } => edit.field.insert_text("    ", &wf),
                event => {
                    edit.field.handle(event, &mut clipboard, &wf);
                }
            }
        }
        // Clicking places the caret; the wheel scrolls.
        let inside = cursor.0 >= box_x
            && cursor.0 < box_x + box_w
            && cursor.1 >= box_y
            && cursor.1 < box_y + box_h;
        let content_h = edit.field.line_count() as f32 * line_h + 2.0 * pad;
        if inside && input.scroll_delta != 0.0 {
            let scroll = edit.field.scroll() - input.scroll_delta * line_h * 3.0;
            edit.field.set_scroll(scroll, content_h - box_h);
        }
        if inside && clicked {
            edit.field.seek_cursor_to_point(
                cursor.0 - box_x - pad,
                cursor.1 - box_y - pad + edit.field.scroll(),
                line_h,
                &wf,
            );
        }
        edit.field.scroll_to_cursor(box_h, line_h, pad);

        elements.push(MenuElement::Rect {
            x: box_x,
            y: box_y,
            w: box_w,
            h: box_h,
            corner_radius: 0.0,
            color: [0.0, 0.0, 0.0, 0.75],
        });
        elements.push(MenuElement::ScissorPush {
            x: box_x + gs,
            y: box_y + gs,
            w: box_w - 2.0 * gs,
            h: box_h - 2.0 * gs,
        });
        let value = edit.field.value();
        let caret = edit.field.cursor();
        let top = box_y + pad - edit.field.scroll();
        let mut caret_drawn = false;
        for (i, (begin, end)) in edit.field.lines().iter().enumerate() {
            let ly = top + i as f32 * line_h;
            if ly + line_h < box_y || ly > box_y + box_h {
                continue;
            }
            let shown = &value[*begin..*end];
            elements.push(MenuElement::Text {
                x: box_x + pad,
                y: ly,
                text: shown.into(),
                scale: fs,
                color: WHITE,
                centered: false,
            });
            if !caret_drawn && caret >= *begin && caret <= *end {
                caret_drawn = true;
                if edit.field.caret_visible() {
                    let cx = box_x + pad + wf(&value[*begin..caret]);
                    elements.push(MenuElement::Rect {
                        x: cx,
                        y: ly - gs,
                        w: gs,
                        h: fs + 2.0 * gs,
                        corner_radius: 0.0,
                        color: [0.82, 0.82, 0.82, 1.0],
                    });
                }
            }
        }
        elements.push(MenuElement::ScissorPop);
        push_scrollbar(
            &mut elements,
            box_x + box_w,
            box_y,
            box_h,
            content_h,
            edit.field.scroll(),
            gs,
            8.0 * gs,
        );

        let bottom = screen_h - btn_h - 6.0 * gs;
        let half = 100.0 * gs;
        let save = push_button(
            &mut elements,
            &mut any_hovered,
            cursor,
            cx - half - 3.0 * gs,
            bottom,
            half,
            btn_h,
            gs,
            "Save",
            dirty,
        ) && clicked;
        let cancel = push_button(
            &mut elements,
            &mut any_hovered,
            cursor,
            cx + 3.0 * gs,
            bottom,
            half,
            btn_h,
            gs,
            if dirty { "Discard" } else { "Back" },
            true,
        ) && clicked;
        if save {
            let edit = self.world_server.editing.take().unwrap();
            let message = match std::fs::write(&edit.path, edit.field.value()) {
                Ok(()) => format!("Saved {name}; it applies the next time the world starts."),
                Err(e) => format!("Couldn't save {name}: {e}"),
            };
            self.world_server
                .installs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(message);
        } else if cancel || escape {
            self.world_server.editing = None;
        }
        MainMenuResult {
            elements,
            action: MenuAction::None,
            cursor_pointer: any_hovered,
            clicked_button: clicked && any_hovered,
        }
    }
}

fn clip(text: &str, max_w: f32, width: &dyn Fn(&str) -> f32) -> String {
    super::friends_layout::ellipsize(text, max_w, width)
}
