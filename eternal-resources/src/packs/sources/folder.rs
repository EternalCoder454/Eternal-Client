//! Read-only lexical discovery using shared setup-time filesystem policy.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use pomme_text::Component;

use super::symlinks::prepare_pack_path;
use super::{RepositorySource, SymlinkPolicy};
use crate::pack_resources::{FileResourcesSupplier, PackType, PathResourcesSupplier};
use crate::packs::{
    Pack, PackEnablementConfig, PackFormat, PackId, PackLocationInfo, PackMetadata,
    ResourcesSupplier,
};

/// Box a clone in the repository and retain this handle for explicit updates.
/// Definitions change immediately; the repository catalog changes only on
/// reload.
#[derive(Clone)]
pub struct FolderRepositorySource {
    state: Rc<RefCell<FolderState>>,
}

struct FolderState {
    roots: Vec<PathBuf>,
    excluded_cache: Option<PathBuf>,
    pack_type: PackType,
    target: Option<PackFormat>,
    allowed_symlinks: SymlinkPolicy,
    discovered: HashMap<PathBuf, PackId>,
    prescanned: Option<Vec<ScannedPack>>,
}

impl FolderState {
    fn params(&self) -> FolderScan {
        FolderScan {
            roots: self.roots.clone(),
            excluded_cache: self.excluded_cache.clone(),
            pack_type: self.pack_type,
            target: self.target,
            allowed_symlinks: self.allowed_symlinks.clone(),
        }
    }
}

impl FolderRepositorySource {
    /// No I/O, directory creation, canonicalization or implicit policy loading.
    pub fn new(
        roots: Vec<PathBuf>,
        excluded_cache: Option<PathBuf>,
        pack_type: PackType,
        target: Option<PackFormat>,
    ) -> Self {
        Self {
            state: Rc::new(RefCell::new(FolderState {
                roots,
                excluded_cache,
                pack_type,
                target,
                allowed_symlinks: SymlinkPolicy::default(),
                discovered: HashMap::new(),
                prescanned: None,
            })),
        }
    }

    pub fn set_paths(&self, roots: Vec<PathBuf>, excluded_cache: Option<PathBuf>) {
        let mut state = self.state.borrow_mut();
        state.roots = roots;
        state.excluded_cache = excluded_cache;
    }

    /// What a worker needs to scan the folders as `load_packs` would.
    pub fn scan_params(&self) -> FolderScan {
        self.state.borrow().params()
    }

    /// The next `load_packs` builds from this scan instead of the disk.
    pub fn set_scanned(&self, scanned: Vec<ScannedPack>) {
        self.state.borrow_mut().prescanned = Some(scanned);
    }

    pub fn set_target_format(&self, target: Option<PackFormat>) {
        self.state.borrow_mut().target = target;
    }

    pub fn set_symlink_policy(&self, policy: SymlinkPolicy) {
        self.state.borrow_mut().allowed_symlinks = policy;
    }
}

/// How deep folders of packs nest under a discovery root.
const MAX_FOLDER_DEPTH: u32 = 3;

/// Everything a folder scan reads, as plain `Send` data. Take one with
/// [`FolderRepositorySource::scan_params`], run [`FolderScan::run`] on a
/// worker, then hand the result to [`FolderRepositorySource::set_scanned`].
#[derive(Clone)]
pub struct FolderScan {
    roots: Vec<PathBuf>,
    excluded_cache: Option<PathBuf>,
    pack_type: PackType,
    target: Option<PackFormat>,
    allowed_symlinks: SymlinkPolicy,
}

/// One pack the scan found and read: all the disk work is done, and only
/// the `Rc` supplier is left to build on the thread that owns the catalog.
pub struct ScannedPack {
    /// The entry as listed, the key of the id association.
    path: PathBuf,
    /// The path to open, after symlinks resolve.
    effective: PathBuf,
    is_dir: bool,
    location: PackLocationInfo,
    metadata: PackMetadata,
}

impl FolderScan {
    /// Walks the roots, reading each pack's `pack.mcmeta`.
    pub fn run(&self) -> Vec<ScannedPack> {
        let mut roots = HashSet::new();
        let mut entries_seen = HashSet::new();
        let mut scanned = Vec::new();
        let excluded = |path: &Path| {
            self.excluded_cache
                .as_ref()
                .is_some_and(|cache| path.starts_with(cache))
        };
        // Eternal: a directory with no `pack.mcmeta` is a folder of packs,
        // scanned in turn; its packs' ids carry the folder path
        // (`file/PvP/Pack`). Folders nest at most `MAX_FOLDER_DEPTH`
        // deep.
        let mut dirs: Vec<(PathBuf, String, u32)> = Vec::new();
        for root in &self.roots {
            if !roots.insert(root) || excluded(root) {
                continue;
            }
            dirs.push((root.clone(), String::new(), 0));
        }
        while let Some((dir, prefix, depth)) = dirs.pop() {
            // Like Java, an unlistable optional root contributes no packs.
            // COMPAT: Directory creation belongs to AppCore, not this
            // source.
            let entries = match std::fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(error) => {
                    tracing::warn!(path = %dir.display(), %error, "Cannot scan resource pack discovery root; skipping root");
                    continue;
                }
            };
            for entry in entries {
                // Vanilla `FolderRepositorySource.loadPacks` logs an I/O
                // error part-way through a root and keeps what it found.
                let entry = match entry {
                    Ok(entry) => entry,
                    Err(error) => {
                        tracing::warn!(path = %dir.display(), %error, "Cannot read resource pack discovery entry; stopping this root");
                        break;
                    }
                };
                let path = entry.path();
                if excluded(&path) || !entries_seen.insert(path.clone()) {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                // Eternal: the clean copy `zip_repair` writes beside a
                // "protected" zip is that pack, not a second one.
                if name.ends_with(".eternal-repaired.zip")
                    || name.ends_with(".eternal-repaired.source")
                    || (name.contains(".eternal-repaired.") && name.ends_with(".partial"))
                {
                    continue;
                }
                if depth < MAX_FOLDER_DEPTH
                    && entry.file_type().is_ok_and(|kind| kind.is_dir())
                    && !path.join("pack.mcmeta").exists()
                {
                    dirs.push((path, format!("{prefix}{name}/"), depth + 1));
                    continue;
                }
                let location = PackLocationInfo {
                    id: format!("file/{prefix}{name}"),
                    title: Component::text(name),
                    known_pack_info: None,
                };
                let prepared = (|| -> io::Result<_> {
                    let (effective, kind) =
                        prepare_pack_path(&path, entry.file_type()?, &self.allowed_symlinks)?;
                    let is_dir = kind.is_dir();
                    let resources: Rc<dyn ResourcesSupplier> = if is_dir {
                        Rc::new(PathResourcesSupplier::new(effective.clone()))
                    } else if kind.is_file()
                        && effective.extension().is_some_and(|ext| ext == "zip")
                    {
                        Rc::new(FileResourcesSupplier::new(effective.clone()))
                    } else {
                        return Ok(None);
                    };
                    let metadata = Pack::read_metadata(
                        &location,
                        resources.as_ref(),
                        self.pack_type,
                        self.target,
                    )?;
                    Ok(metadata.map(|metadata| (effective, is_dir, metadata)))
                })();
                let (effective, is_dir, metadata) = match prepared {
                    Ok(Some(prepared)) => prepared,
                    Ok(None) => {
                        tracing::warn!(path = %path.display(), "Not a resource pack or missing pack metadata; skipping entry");
                        continue;
                    }
                    Err(error) => {
                        tracing::warn!(path = %path.display(), %error, "Cannot prepare resource pack; skipping entry");
                        continue;
                    }
                };
                scanned.push(ScannedPack {
                    path,
                    effective,
                    is_dir,
                    location,
                    metadata,
                });
            }
        }
        scanned
    }
}

impl RepositorySource for FolderRepositorySource {
    fn load_packs(&mut self) -> io::Result<Vec<Pack>> {
        // Eternal: a scan a worker finished is used once; otherwise scan here.
        let (scan, ready) = {
            let mut state = self.state.borrow_mut();
            (state.params(), state.prescanned.take())
        };
        let scanned = ready.unwrap_or_else(|| scan.run());
        let mut discovered = HashMap::new();
        let mut packs = Vec::new();
        {
            let state = self.state.borrow();
            for pack in scanned {
                // Allocate only after metadata and its independent close
                // succeeded.
                let id = state
                    .discovered
                    .get(&pack.path)
                    .cloned()
                    .unwrap_or_else(PackId::allocate);
                discovered.insert(pack.path, id.clone());
                let resources: Rc<dyn ResourcesSupplier> = if pack.is_dir {
                    Rc::new(PathResourcesSupplier::new(pack.effective))
                } else {
                    Rc::new(FileResourcesSupplier::new(pack.effective))
                };
                packs.push(Pack::with_id(
                    id,
                    pack.location,
                    pack.metadata,
                    PackEnablementConfig::DISCOVERED,
                    resources,
                ));
            }
        }
        // A scan replaces the associations, dropping packs from skipped roots.
        self.state.borrow_mut().discovered = discovered;
        Ok(packs)
    }
}

#[cfg(test)]
mod repository_source_tests {
    use std::fs;

    use super::super::tests;
    use super::super::tests::METADATA;
    use super::{FolderRepositorySource, RepositorySource};
    use crate::pack_resources::PackType;
    use crate::test_dir::TempDir;

    fn fixture() -> (TempDir, FolderRepositorySource) {
        let temp = TempDir::new().unwrap();
        let source = FolderRepositorySource::new(
            vec![temp.0.clone()],
            None,
            PackType::ClientResources,
            None,
        );
        (temp, source)
    }

    #[test]
    fn test_load_packs_empty() {
        let (_temp, mut source) = fixture();
        tests::test_load_packs_empty(&mut source);
    }

    #[test]
    fn test_load_packs_directory() {
        let (temp, mut source) = fixture();
        let path = temp.0.join("directory-pack");
        fs::create_dir(&path).unwrap();
        fs::write(path.join("pack.mcmeta"), METADATA).unwrap();
        tests::test_load_packs(&mut source, &["file/directory-pack"]);
    }

    #[test]
    fn a_folder_without_metadata_holds_packs() {
        let (dir, mut source) = fixture();
        let pack = dir.0.join("PvP").join("Clear Water");
        fs::create_dir_all(&pack).unwrap();
        fs::write(pack.join("pack.mcmeta"), METADATA).unwrap();
        let packs = source.load_packs().unwrap();
        assert_eq!(packs.len(), 1);
        assert_eq!(packs[0].location().id, "file/PvP/Clear Water");
    }

    #[test]
    fn a_worker_scan_matches_the_inline_one() {
        let (dir, mut source) = fixture();
        tests::write_zip_pack(&dir.0.join("a.zip"));
        fs::write(dir.0.join("broken.zip"), b"not a zip").unwrap();
        let folder = dir.0.join("Folder");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("pack.mcmeta"), METADATA).unwrap();
        let nested = dir.0.join("PvP").join("Clear");
        fs::create_dir_all(&nested).unwrap();
        fs::write(nested.join("pack.mcmeta"), METADATA).unwrap();
        // The scan runs on another thread; the catalog is built here.
        let params = source.scan_params();
        let scanned = std::thread::spawn(move || params.run()).join().unwrap();
        // Remove the packs: building from the scan must not read the disk.
        fs::remove_dir_all(&dir.0).unwrap();
        source.set_scanned(scanned);
        let mut ids: Vec<_> = source
            .load_packs()
            .unwrap()
            .iter()
            .map(|pack| pack.location().id.clone())
            .collect();
        ids.sort();
        assert_eq!(ids, ["file/Folder", "file/PvP/Clear", "file/a.zip"]);
        // A scan is used once; the next load reads the (now empty) disk.
        assert!(source.load_packs().unwrap().is_empty());
    }

    #[test]
    fn test_load_packs_zip() {
        let (temp, mut source) = fixture();
        tests::write_zip_pack(&temp.0.join("pack.zip"));
        tests::test_load_packs(&mut source, &["file/pack.zip"]);
    }
}

// Windows symlink admission needs a separately enabled symlink-capable
// environment.
#[cfg(all(test, unix))]
mod path_validation {
    use std::fs;
    use std::os::unix::fs::symlink;

    use super::super::path_validation::assert_load_packs_catalog;
    use super::super::tests::METADATA;
    use super::FolderRepositorySource;
    use crate::pack_resources::PackType;
    use crate::test_dir::TempDir;

    #[test]
    fn load_packs_omits_forbidden_symlinks() {
        for kind in ["root", "directory", "file"] {
            let temp = TempDir::new().unwrap();
            let discovery = temp.0.join("discovery");
            let outside = temp.0.join("outside");
            let good = discovery.join("good");
            let candidate = discovery.join("forbidden");
            for pack in [&good, &outside] {
                fs::create_dir_all(pack).unwrap();
                fs::write(pack.join("pack.mcmeta"), METADATA).unwrap();
            }
            fs::write(outside.join("sentinel.txt"), b"outside sentinel").unwrap();
            if kind == "root" {
                symlink(&outside, &candidate).unwrap();
            } else {
                fs::create_dir_all(candidate.join("assets/test")).unwrap();
                fs::write(candidate.join("pack.mcmeta"), METADATA).unwrap();
                let target = if kind == "directory" {
                    outside.clone()
                } else {
                    outside.join("sentinel.txt")
                };
                symlink(target, candidate.join("assets/test/forbidden")).unwrap();
            }
            assert_eq!(fs::read(candidate.join("pack.mcmeta")).unwrap(), METADATA);
            let mut source =
                FolderRepositorySource::new(vec![discovery], None, PackType::ClientResources, None);
            assert_load_packs_catalog(&mut source, &["file/good"]);
        }
    }
}
