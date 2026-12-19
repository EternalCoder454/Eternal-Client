// Eternal: what the Modrinth screens know: the search, the pictures, the
// installed packs, the open project and the downloads under way. Each piece of
// work is a `BgLoad` polled in `tick`, so nothing here waits on the network or
// the disk. GPL-3.0-or-later.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eternal_modrinth::api::{
    Category, Hit, Installed, Kind, PAGE_SIZE, Project, SearchQuery, SearchResponse, Sort, Version,
};
use eternal_modrinth::install::Progress;
use eternal_modrinth::markdown::{Block, Line};
use eternal_modrinth::{DEFAULT_GAME_VERSION, client, hashes, install, markdown};

use crate::ui::menu::bg_load::BgLoad;

type Net<T> = BgLoad<client::Result<T>>;
/// A decoded picture and its side.
type Thumb = (Vec<u8>, u32);
type InstalledScan = (Vec<Installed>, HashMap<String, String>);

/// How long typing must rest before the search runs.
const DEBOUNCE: Duration = Duration::from_millis(300);
/// How many pictures load at once.
const IMAGE_WORKERS: usize = 4;
/// Atlas rebuilds are spaced this far apart while pictures stream in.
const ATLAS_SPACING: Duration = Duration::from_millis(120);
/// How long a finished download's message stays up.
const STATUS_LIFE: Duration = Duration::from_secs(8);
/// Gives up turning a replaced pack back on after this long.
const REENABLE_PATIENCE: Duration = Duration::from_secs(10);

pub enum Img {
    Loading,
    Ready(Arc<Vec<u8>>, u32),
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Description,
    Gallery,
    Versions,
}

pub struct Status {
    pub text: String,
    pub error: bool,
    since: Instant,
}

/// A download under way.
pub struct Job {
    pub project_id: String,
    pub label: String,
    pub progress: Arc<Progress>,
    load: Net<Finished>,
    kind: Kind,
    /// A pack to turn on again once the new file is in.
    reenable: bool,
}

struct Finished {
    file_name: String,
    replaced: Option<String>,
}

/// Eternal: downloads `version`'s required dependencies into `dir`, each the
/// version it names or the newest for this game version, skipping those
/// whose file is already there. A dependency that fails is logged and left
/// out: the pack itself is installed.
fn install_dependencies(version: &Version, dir: &Path, progress: &Arc<Progress>) {
    for dependency in version.dependencies.iter().filter(|d| d.required()) {
        let Some(project) = &dependency.project_id else {
            continue;
        };
        let found = client::versions(project, Some(DEFAULT_GAME_VERSION)).map(|versions| {
            versions
                .into_iter()
                .find(|v| dependency.version_id.as_ref().is_none_or(|id| *id == v.id))
        });
        let file = match found {
            Ok(Some(v)) => v.primary_file().cloned(),
            Ok(None) => None,
            Err(e) => {
                tracing::info!("Modrinth dependency {project}: {e}");
                continue;
            }
        };
        let Some(file) = file else {
            tracing::info!("Modrinth dependency {project} has no file for this version");
            continue;
        };
        if dir.join(&file.filename).exists() {
            continue;
        }
        match install::download(&file, dir, progress) {
            Ok(path) => tracing::info!("Installed dependency {}", path.display()),
            Err(e) => tracing::info!("Modrinth dependency {project}: {e}"),
        }
    }
}

pub struct ProjectState {
    pub id: String,
    pub hit: Hit,
    pub detail: Option<Project>,
    detail_load: Option<Net<Project>>,
    pub error: Option<String>,
    pub tab: Tab,
    pub all_versions: bool,
    /// Versions for the default game version, and for every one.
    pub versions: Option<Vec<Version>>,
    pub versions_all: Option<Vec<Version>>,
    versions_load: Option<(bool, Net<Vec<Version>>)>,
    pub versions_error: Option<String>,
    pub blocks: Vec<Block>,
    pub lines: Option<(i32, Vec<Line>)>,
}

/// An event `tick` leaves for the menu, which owns the rest of the state.
pub enum Event {
    Installed {
        kind: Kind,
        file_name: String,
        replaced: Option<String>,
    },
}

pub struct ModrinthUi {
    kind: Kind,
    pub sort: Sort,
    pub selected: Vec<String>,
    /// Every version when `None`.
    pub game_version: Option<String>,
    /// What the search field says, and when that last changed.
    typed: String,
    typed_at: Option<Instant>,
    applied_text: String,
    base: Option<SearchQuery>,
    pub results: Vec<Hit>,
    pub total: u32,
    search: Option<(SearchQuery, Net<SearchResponse>)>,
    cache: HashMap<SearchQuery, SearchResponse>,
    pub error: Option<String>,
    /// Each kind's categories as (Modrinth's group header, name).
    categories: HashMap<Kind, Vec<(String, String)>>,
    /// Eternal: the Filters panel is open over the results.
    pub filters_open: bool,
    category_load: Option<(Kind, Net<Vec<Category>>)>,
    images: HashMap<String, Img>,
    image_queue: VecDeque<(String, u32)>,
    image_jobs: Vec<(String, BgLoad<Option<Thumb>>)>,
    atlas_dirty: Option<Instant>,
    atlas_sent: Option<Instant>,
    pub installed: HashMap<String, Installed>,
    /// The sha1 of each local file, by file name.
    local_sha1: HashMap<String, String>,
    installed_for: Option<Kind>,
    installed_stale: bool,
    installed_load: Option<Net<InstalledScan>>,
    pub project: Option<ProjectState>,
    pub jobs: Vec<Job>,
    pub status: Option<Status>,
    enabled_files: HashSet<String>,
    reenable: Option<(String, Instant)>,
    /// Where the results list was scrolled when a project opened.
    pub browse_scroll: f32,
    /// A link the cursor is over, for the footer.
    pub hover_link: Option<String>,
    /// Whether a Modrinth screen is up (the pack state is only kept then).
    active: bool,
}

impl Default for ModrinthUi {
    fn default() -> Self {
        Self::new()
    }
}

impl ModrinthUi {
    pub fn new() -> Self {
        Self {
            kind: Kind::ResourcePack,
            sort: Sort::Relevance,
            selected: Vec::new(),
            game_version: Some(DEFAULT_GAME_VERSION.to_owned()),
            typed: String::new(),
            typed_at: None,
            applied_text: String::new(),
            base: None,
            results: Vec::new(),
            total: 0,
            search: None,
            cache: HashMap::new(),
            error: None,
            categories: HashMap::new(),
            filters_open: false,
            category_load: None,
            images: HashMap::new(),
            image_queue: VecDeque::new(),
            image_jobs: Vec::new(),
            atlas_dirty: None,
            atlas_sent: None,
            installed: HashMap::new(),
            local_sha1: HashMap::new(),
            installed_for: None,
            installed_stale: false,
            installed_load: None,
            project: None,
            jobs: Vec::new(),
            status: None,
            enabled_files: HashSet::new(),
            reenable: None,
            browse_scroll: 0.0,
            hover_link: None,
            active: false,
        }
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// Opens the browser for `kind`, keeping the session's caches.
    pub fn open(&mut self, kind: Kind) {
        self.filters_open = false;
        if self.kind != kind {
            self.selected.clear();
            self.base = None;
            self.results.clear();
            self.installed.clear();
            self.installed_for = None;
        }
        self.kind = kind;
        self.active = true;
        self.project = None;
        self.error = None;
        self.mark_atlas_dirty();
        // Each visit starts with an empty search box.
        self.typed.clear();
        self.applied_text.clear();
        self.typed_at = None;
    }

    pub fn leave(&mut self) {
        self.active = false;
    }

    pub fn needs_pack_state(&self) -> bool {
        self.active || self.reenable.is_some() || !self.jobs.is_empty()
    }

    pub fn set_enabled_files(&mut self, files: HashSet<String>) {
        self.enabled_files = files;
    }

    pub fn is_enabled(&self, file_name: &str) -> bool {
        self.enabled_files.contains(file_name)
    }

    /// The pack file to turn on once the scan has seen it, if one waits.
    pub fn reenable_target(&mut self, scanning: bool) -> Option<String> {
        let (name, since) = self.reenable.as_ref()?;
        if since.elapsed() > REENABLE_PATIENCE {
            self.reenable = None;
            return None;
        }
        (!scanning).then(|| name.clone())
    }

    pub fn reenable_done(&mut self) {
        self.reenable = None;
    }

    pub fn set_status(&mut self, text: impl Into<String>, error: bool) {
        self.status = Some(Status {
            text: text.into(),
            error,
            since: Instant::now(),
        });
    }

    // ---- search ----

    /// The search field's text this frame; applies it once typing rests.
    pub fn typed_text(&mut self, text: &str) {
        if self.typed != text {
            self.typed = text.to_owned();
            self.typed_at = Some(Instant::now());
        }
        if let Some(at) = self.typed_at
            && at.elapsed() >= DEBOUNCE
        {
            self.typed_at = None;
            self.applied_text = self.typed.clone();
        }
    }

    fn wanted(&self) -> SearchQuery {
        SearchQuery {
            kind: self.kind,
            text: self.applied_text.clone(),
            sort: self.sort,
            categories: self.selected.clone(),
            game_version: self.game_version.clone(),
            offset: 0,
        }
    }

    /// Eternal: the open kind's categories by group, in Modrinth's order
    /// of first appearance, each group's names sorted.
    pub fn category_groups(&self) -> Vec<(String, Vec<String>)> {
        let mut groups: Vec<(String, Vec<String>)> = Vec::new();
        for (header, name) in self
            .categories
            .get(&self.kind)
            .map_or(&[][..], Vec::as_slice)
        {
            match groups.iter_mut().find(|(h, _)| h == header) {
                Some((_, names)) => names.push(name.clone()),
                None => groups.push((header.clone(), vec![name.clone()])),
            }
        }
        for (_, names) in &mut groups {
            names.sort();
        }
        groups
    }

    pub fn toggle_category(&mut self, name: &str) {
        if let Some(i) = self.selected.iter().position(|c| c == name) {
            self.selected.remove(i);
        } else {
            self.selected.push(name.to_owned());
        }
    }

    pub fn toggle_version_filter(&mut self) {
        self.game_version = match self.game_version {
            Some(_) => None,
            None => Some(DEFAULT_GAME_VERSION.to_owned()),
        };
    }

    pub fn retry(&mut self) {
        self.error = None;
        self.base = None;
        self.categories.remove(&self.kind);
    }

    fn start_search(&mut self, query: SearchQuery) {
        if let Some(hit) = self.cache.get(&query).cloned() {
            self.accept(&query, hit);
            return;
        }
        let q = query.clone();
        self.search = Some((query, BgLoad::spawn(move || client::search(&q))));
    }

    fn accept(&mut self, query: &SearchQuery, response: SearchResponse) {
        let base = self.base.as_ref();
        let current = base.is_some_and(|b| {
            SearchQuery {
                offset: 0,
                ..query.clone()
            } == *b
        });
        if current && query.offset as usize == self.results.len() {
            self.total = response.total_hits;
            self.results.extend(response.hits);
            self.error = None;
        }
    }

    /// Whether more results wait on the server, and none are on their way.
    pub fn wants_more(&self) -> bool {
        self.search.is_none()
            && self.error.is_none()
            && self.base.is_some()
            && (self.results.len() as u32) < self.total
    }

    pub fn load_more(&mut self) {
        if let Some(base) = self.base.clone() {
            let query = SearchQuery {
                offset: self.results.len() as u32,
                ..base
            };
            self.start_search(query);
        }
    }

    pub fn searching(&self) -> bool {
        self.search.is_some() || (self.base.is_none() && self.error.is_none())
    }

    // ---- pictures ----

    /// The picture at `url`, asking for it if it hasn't been.
    pub fn image(&mut self, url: &str, cell: u32) -> Option<&Img> {
        if !self.images.contains_key(url) {
            self.images.insert(url.to_owned(), Img::Loading);
            self.image_queue.push_back((url.to_owned(), cell));
        }
        self.images.get(url)
    }

    pub fn touch_atlas(&mut self) {
        self.mark_atlas_dirty();
    }

    fn mark_atlas_dirty(&mut self) {
        self.atlas_dirty.get_or_insert_with(Instant::now);
    }

    /// The pictures the open screen draws, once they changed.
    pub fn take_atlas_images(&mut self) -> Option<Vec<(String, Vec<u8>, u32)>> {
        self.atlas_dirty?;
        if self.atlas_sent.is_some_and(|t| t.elapsed() < ATLAS_SPACING) {
            return None;
        }
        self.atlas_dirty = None;
        self.atlas_sent = Some(Instant::now());
        let mut urls: Vec<String> = Vec::new();
        if let Some(p) = &self.project {
            urls.extend(p.hit.icon_url.clone());
            if let Some(d) = &p.detail {
                urls.extend(d.gallery.iter().map(|g| g.url.clone()));
            }
        } else {
            urls.extend(self.results.iter().filter_map(|h| h.icon_url.clone()));
        }
        let images: Vec<_> = urls
            .into_iter()
            .filter_map(|url| match self.images.get(&url) {
                Some(Img::Ready(rgba, side)) => Some((url, rgba.as_ref().clone(), *side)),
                _ => None,
            })
            .collect();
        (!images.is_empty()).then_some(images)
    }

    // ---- installed ----

    pub fn installed_for_project(&self, id: &str) -> Option<&Installed> {
        self.installed.get(id)
    }

    /// Whether `version` is the one on disk for its project.
    pub fn has_version(&self, project_id: &str, version: &Version) -> bool {
        self.installed.get(project_id).is_some_and(|i| {
            self.local_sha1
                .get(&i.file_name)
                .is_some_and(|sha| version.has_sha1(sha))
        })
    }

    // ---- project ----

    pub fn open_project(&mut self, hit: &Hit) {
        let id = hit.project_id.clone();
        let detail_load = {
            let id = id.clone();
            Some(BgLoad::spawn(move || client::project(&id)))
        };
        self.project = Some(ProjectState {
            id,
            hit: hit.clone(),
            detail: None,
            detail_load,
            error: None,
            tab: Tab::Description,
            all_versions: false,
            versions: None,
            versions_all: None,
            versions_load: None,
            versions_error: None,
            blocks: Vec::new(),
            lines: None,
        });
        self.mark_atlas_dirty();
    }

    pub fn close_project(&mut self) {
        self.project = None;
        self.mark_atlas_dirty();
    }

    // ---- installs ----

    pub fn job_for(&self, project_id: &str) -> Option<&Job> {
        self.jobs.iter().find(|j| j.project_id == project_id)
    }

    /// Starts downloading `version`'s primary file into `dir`. `replaces` is
    /// the file an update takes the place of.
    pub fn start_install(
        &mut self,
        project_id: &str,
        title: &str,
        version: &Version,
        dir: PathBuf,
        replaces: Option<String>,
    ) {
        if self.job_for(project_id).is_some() {
            return;
        }
        let Some(file) = version.primary_file().cloned() else {
            self.set_status("This version has no file to download", true);
            return;
        };
        let progress = Arc::new(Progress::default());
        let shared = progress.clone();
        let reenable = replaces
            .as_deref()
            .is_some_and(|name| self.is_enabled(name));
        let version = version.clone();
        let load = BgLoad::spawn(move || {
            let path = install::download(&file, &dir, &shared)?;
            install_dependencies(&version, &dir, &shared);
            let file_name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            // The old file goes only once the new one is whole.
            let replaced = match replaces {
                Some(old) if old != file_name && install::safe_file_name(&old).is_ok() => {
                    std::fs::remove_file(dir.join(&old)).ok().map(|()| old)
                }
                _ => None,
            };
            Ok(Finished {
                file_name,
                replaced,
            })
        });
        self.jobs.push(Job {
            project_id: project_id.to_owned(),
            label: title.to_owned(),
            progress,
            load,
            kind: self.kind,
            reenable,
        });
    }

    /// Eternal: how many installed packs the last check found an update for.
    pub fn update_count(&self) -> usize {
        self.installed
            .values()
            .filter(|i| i.update.is_some())
            .count()
    }

    /// Eternal: starts every update the last check found, each replacing its
    /// old file in `dir`.
    pub fn update_all(&mut self, dir: &Path) {
        let mut updates: Vec<_> = self
            .installed
            .values()
            .filter_map(|i| {
                let update = i.update.clone()?;
                Some((i.project_id.clone(), update, i.file_name.clone()))
            })
            .collect();
        updates.sort_by(|a, b| a.2.cmp(&b.2));
        for (project_id, version, old) in updates {
            let title = version.name.clone();
            self.start_install(&project_id, &title, &version, dir.to_path_buf(), Some(old));
        }
    }

    // ---- the frame's polling ----

    /// Polls every worker; returns what the menu must act on. `dir` is the
    /// open kind's pack folder.
    pub fn tick(&mut self, dir: &Path) -> Vec<Event> {
        let mut events = Vec::new();
        if self
            .status
            .as_ref()
            .is_some_and(|s| s.since.elapsed() > STATUS_LIFE)
        {
            self.status = None;
        }

        // The search: a new want, then its answer.
        if self.active && self.project.is_none() {
            let want = self.wanted();
            if self.base.as_ref() != Some(&want) {
                self.base = Some(want.clone());
                self.results.clear();
                self.total = 0;
                self.error = None;
                self.search = None;
                self.start_search(want);
            }
        }
        if let Some((query, load)) = &self.search
            && let Some(result) = load.poll()
        {
            let query = query.clone();
            self.search = None;
            match result {
                Ok(response) => {
                    self.cache.insert(query.clone(), response.clone());
                    self.accept(&query, response);
                }
                Err(e) => {
                    tracing::info!("Modrinth search failed: {e}");
                    self.error = Some(e);
                }
            }
        }
        // Rows that came from the cache have icons to fetch.
        if self.results.len() as u32 > PAGE_SIZE * 50 {
            self.results.truncate((PAGE_SIZE * 50) as usize);
        }

        // Categories, once per kind.
        if self.active && self.category_load.is_none() && !self.categories.contains_key(&self.kind)
        {
            let kind = self.kind;
            self.category_load = Some((kind, BgLoad::spawn(move || client::categories(kind))));
        }
        if let Some((kind, load)) = &self.category_load
            && let Some(result) = load.poll()
        {
            let kind = *kind;
            self.category_load = None;
            // A failure keeps the list empty for the session; chips are a
            // nicety.
            let names = result
                .map(|c| c.into_iter().map(|c| (c.header, c.name)).collect())
                .unwrap_or_default();
            self.categories.insert(kind, names);
        }

        // Which local packs are Modrinth's.
        // Eternal: a world server's add-ons are known from the world's own
        // record, not by hashing a folder.
        if self.active
            && !self.kind.is_server()
            && self.installed_load.is_none()
            && (self.installed_stale || self.installed_for != Some(self.kind))
        {
            self.installed_stale = false;
            self.installed_for = Some(self.kind);
            let (kind, dir) = (self.kind, dir.to_owned());
            self.installed_load = Some(BgLoad::spawn(move || check_installed(kind, &dir)));
        }
        if let Some(load) = &self.installed_load
            && let Some(result) = load.poll()
        {
            self.installed_load = None;
            match result {
                Ok((list, sha1s)) => {
                    self.installed = list
                        .into_iter()
                        .map(|i| (i.project_id.clone(), i))
                        .collect();
                    self.local_sha1 = sha1s;
                }
                Err(e) => tracing::info!("Modrinth update check failed: {e}"),
            }
        }

        self.tick_images();
        self.tick_project();

        // Downloads.
        let mut i = 0;
        while i < self.jobs.len() {
            if let Some(result) = self.jobs[i].load.poll() {
                let job = self.jobs.remove(i);
                match result {
                    Ok(done) => {
                        self.set_status(format!("Installed {}", job.label), false);
                        self.installed_stale = true;
                        if job.reenable {
                            self.reenable = Some((done.file_name.clone(), Instant::now()));
                        }
                        events.push(Event::Installed {
                            kind: job.kind,
                            file_name: done.file_name,
                            replaced: done.replaced,
                        });
                    }
                    Err(e) => {
                        tracing::warn!("Modrinth install of {} failed: {e}", job.label);
                        self.set_status(format!("{}: {e}", job.label), true);
                    }
                }
            } else {
                i += 1;
            }
        }
        events
    }

    fn tick_images(&mut self) {
        let mut i = 0;
        while i < self.image_jobs.len() {
            if let Some(done) = self.image_jobs[i].1.poll() {
                let (url, _) = self.image_jobs.remove(i);
                let img = match done {
                    Some((rgba, side)) => Img::Ready(Arc::new(rgba), side),
                    None => Img::Failed,
                };
                self.images.insert(url, img);
                self.mark_atlas_dirty();
            } else {
                i += 1;
            }
        }
        while self.image_jobs.len() < IMAGE_WORKERS
            && let Some((url, cell)) = self.image_queue.pop_front()
        {
            let fetch = url.clone();
            self.image_jobs.push((
                url,
                BgLoad::spawn(move || {
                    let bytes = client::fetch_image(&fetch).ok()?;
                    client::decode_thumbnail(&bytes, cell).ok()
                }),
            ));
        }
    }

    fn tick_project(&mut self) {
        let kind = self.kind;
        let Some(p) = &mut self.project else { return };
        if let Some(load) = &p.detail_load
            && let Some(result) = load.poll()
        {
            p.detail_load = None;
            match result {
                Ok(detail) => {
                    p.blocks = markdown::parse(&detail.body);
                    p.detail = Some(detail);
                    self.atlas_dirty.get_or_insert_with(Instant::now);
                }
                Err(e) => p.error = Some(e),
            }
        }
        if let Some((all, load)) = &p.versions_load
            && let Some(result) = load.poll()
        {
            let all = *all;
            p.versions_load = None;
            match result {
                Ok(list) if all => p.versions_all = Some(list),
                Ok(list) => p.versions = Some(list),
                Err(e) => p.versions_error = Some(e),
            }
        }
        // Versions load when the tab opens (and for the header's Install).
        // Nothing for this game version: fetch every version too, so the
        // header's Install can fall back to the newest one.
        let all = p.all_versions || p.versions.as_ref().is_some_and(Vec::is_empty);
        let have = if all { &p.versions_all } else { &p.versions };
        if p.versions_load.is_none() && have.is_none() && p.versions_error.is_none() {
            let (id, filter) = (
                p.id.clone(),
                (!all).then(|| {
                    self.game_version
                        .clone()
                        .unwrap_or_else(|| DEFAULT_GAME_VERSION.to_owned())
                }),
            );
            // Eternal: a server's add-on lists only builds for its loader.
            let loaders: &'static [&'static str] = if kind.is_server() {
                kind.loaders()
            } else {
                &[]
            };
            p.versions_load = Some((
                all,
                BgLoad::spawn(move || client::versions_of(&id, filter.as_deref(), loaders)),
            ));
        }
    }
}

/// The folder's packs hashed, and Modrinth asked which it knows. Runs on a
/// worker.
fn check_installed(kind: Kind, dir: &Path) -> client::Result<InstalledScan> {
    let local = hashes::hash_folder(dir);
    let sha1s: HashMap<String, String> = local.iter().cloned().collect();
    let hash_list: Vec<String> = local.iter().map(|(_, h)| h.clone()).collect();
    let found = client::check_updates(&hash_list, kind, DEFAULT_GAME_VERSION)?;
    let mut out = Vec::new();
    for (file_name, sha1) in local {
        if let Some(latest) = found.get(&sha1) {
            out.push(Installed {
                project_id: latest.project_id.clone(),
                file_name,
                update: (!latest.has_sha1(&sha1)).then(|| latest.clone()),
            });
        }
    }
    Ok((out, sha1s))
}

#[cfg(test)]
mod tests {
    use eternal_modrinth::client::{BASE_LOCK, set_api_base};
    use eternal_modrinth::fixture::Fixture;

    use super::*;

    fn pump_until(ui: &mut ModrinthUi, dir: &Path, mut done: impl FnMut(&mut ModrinthUi) -> bool) {
        for _ in 0..1500 {
            ui.tick(dir);
            if done(ui) {
                return;
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        panic!("timed out");
    }

    /// Ticks until a download finishes, returning its event.
    fn next_event(ui: &mut ModrinthUi, dir: &Path) -> Event {
        for _ in 0..1500 {
            if let Some(event) = ui.tick(dir).into_iter().next() {
                return event;
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        panic!("no download finished");
    }

    #[test]
    fn a_required_dependency_is_installed_alongside() {
        let _g = BASE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let fixture = Fixture::start();
        set_api_base(Some(fixture.base.clone()));
        let dir = std::env::temp_dir().join(format!("eternal-modrinth-dep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut version = client::versions("fixgothic", None).unwrap().remove(0);
        version.dependencies = vec![
            eternal_modrinth::api::Dependency {
                project_id: Some("fixpastel".to_owned()),
                version_id: None,
                dependency_type: "required".to_owned(),
            },
            eternal_modrinth::api::Dependency {
                project_id: Some("nothere".to_owned()),
                version_id: None,
                dependency_type: "optional".to_owned(),
            },
        ];
        let progress = Arc::new(Progress::default());
        install_dependencies(&version, &dir, &progress);
        let files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(files, ["Fixture-Pastel-2.0.zip"]);
        // Already there: nothing more.
        install_dependencies(&version, &dir, &progress);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        set_api_base(None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn searches_debounces_and_installs_against_the_fixture() {
        let _g = BASE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let fixture = Fixture::start();
        set_api_base(Some(fixture.base.clone()));
        let dir = std::env::temp_dir().join(format!("eternal-modrinth-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut ui = ModrinthUi::new();
        ui.open(Kind::ResourcePack);
        pump_until(&mut ui, &dir, |ui| !ui.results.is_empty());
        assert_eq!(ui.total, 5);
        pump_until(&mut ui, &dir, |ui| !ui.category_groups().is_empty());

        // Typing waits out the debounce, then the results narrow.
        ui.typed_text("gothic");
        ui.tick(&dir);
        assert_eq!(ui.results.len(), 5, "not yet");
        pump_until(&mut ui, &dir, |ui| {
            ui.typed_text("gothic");
            ui.results.len() == 1
        });
        assert_eq!(ui.results[0].title, "Fixture Gothic");
        assert!(!ui.wants_more());

        // Install the project's newest version and see it installed.
        let hit = ui.results[0].clone();
        ui.open_project(&hit);
        pump_until(&mut ui, &dir, |ui| {
            ui.project
                .as_ref()
                .is_some_and(|p| p.versions.is_some() && p.detail.is_some())
        });
        let version = ui.project.as_ref().unwrap().versions.as_ref().unwrap()[0].clone();
        ui.start_install(&hit.project_id, &hit.title, &version, dir.clone(), None);
        let event = next_event(&mut ui, &dir);
        assert!(
            matches!(&event, Event::Installed { file_name, .. } if file_name == "Fixture-Gothic-2.0.zip")
        );
        assert!(dir.join("Fixture-Gothic-2.0.zip").exists());
        pump_until(&mut ui, &dir, |ui| ui.installed.contains_key("fixgothic"));
        assert!(ui.installed["fixgothic"].update.is_none());
        assert!(ui.has_version("fixgothic", &version));

        set_api_base(None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_old_file_shows_an_update_and_updating_replaces_it() {
        let _g = BASE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let fixture = Fixture::start();
        set_api_base(Some(fixture.base.clone()));
        let dir = std::env::temp_dir().join(format!("eternal-modrinth-upd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("old-pastel.zip"),
            eternal_modrinth::fixture::zip_bytes("fixpastel", "1.0"),
        )
        .unwrap();

        let mut ui = ModrinthUi::new();
        ui.open(Kind::ResourcePack);
        pump_until(&mut ui, &dir, |ui| ui.installed.contains_key("fixpastel"));
        let update = ui.installed["fixpastel"].update.clone().expect("an update");
        assert_eq!(update.version_number, "2.0");
        ui.set_enabled_files(["old-pastel.zip".to_owned()].into());
        ui.start_install(
            "fixpastel",
            "Fixture Pastel",
            &update,
            dir.clone(),
            Some("old-pastel.zip".into()),
        );
        let event = next_event(&mut ui, &dir);
        assert!(
            matches!(&event, Event::Installed { replaced: Some(old), .. } if old == "old-pastel.zip")
        );
        assert!(!dir.join("old-pastel.zip").exists());
        assert!(dir.join("Fixture-Pastel-2.0.zip").exists());
        // It was on, so it asks to be turned on again, once the scan is done.
        assert_eq!(ui.reenable_target(true), None);
        assert_eq!(
            ui.reenable_target(false).as_deref(),
            Some("Fixture-Pastel-2.0.zip")
        );
        pump_until(&mut ui, &dir, |ui| {
            ui.installed
                .get("fixpastel")
                .is_some_and(|i| i.update.is_none())
        });

        set_api_base(None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
