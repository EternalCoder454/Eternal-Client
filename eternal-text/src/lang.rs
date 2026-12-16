use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex, RwLock};

use eternal_resources::{ResourceId, ResourceManager};
use pomme_registry::builtin::ItemKind;

const LANG_PATH: &str = "lang/en_us.json";

/// Eternal: the chosen language, loaded over `en_us` as vanilla's
/// `ClientLanguage` does.
static LANGUAGE: RwLock<String> = RwLock::new(String::new());

/// Eternal: the chosen language's code, `en_us` by default.
pub fn language() -> String {
    let code = LANGUAGE.read().unwrap_or_else(|e| e.into_inner()).clone();
    if code.is_empty() {
        "en_us".to_owned()
    } else {
        code
    }
}

/// Eternal: chooses the language the next resource reload loads; true when
/// it changed.
pub fn set_language(code: &str) -> bool {
    let mut current = LANGUAGE.write().unwrap_or_else(|e| e.into_inner());
    let changed = *current != code;
    *current = code.to_owned();
    if changed {
        UNSENT.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    changed
}

/// Eternal: set when the language changes until the server is told.
static UNSENT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Eternal: whether the server hasn't heard of the language yet; clears it.
pub fn take_unsent() -> bool {
    UNSENT.swap(false, std::sync::atomic::Ordering::Relaxed)
}

/// Values are interned, so strings handed out before a reload stay valid.
static LANG: RwLock<Option<HashMap<String, &'static str>>> = RwLock::new(None);

/// Grows only by strings no earlier load had.
static INTERNED: LazyLock<Mutex<HashSet<&'static str>>> = LazyLock::new(Default::default);

/// Vanilla `ClientLanguage.loadFrom` for `en_us`: every namespace's stack,
/// lowest pack first. With no file at all (before a first-run download) the
/// previous table stays.
pub fn load(resources: &dyn ResourceManager) {
    let Some(files) = read_files(resources) else {
        return;
    };
    // Eternal: a reload whose language files are byte for byte the ones
    // already loaded (most pack toggles) keeps the table without parsing.
    let digest = {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        files.hash(&mut hasher);
        hasher.finish()
    };
    let mut last = LAST_DIGEST.lock().unwrap_or_else(|e| e.into_inner());
    if *last == Some(digest) && LANG.read().unwrap_or_else(|e| e.into_inner()).is_some() {
        return;
    }
    let map = parse(&files);
    *last = Some(digest);
    drop(last);
    let mut interned = INTERNED.lock().unwrap_or_else(|e| e.into_inner());
    let table = map
        .into_iter()
        .map(|(key, value)| {
            let value = match interned.get(value.as_str()) {
                Some(existing) => *existing,
                None => {
                    let leaked: &'static str = Box::leak(value.into_boxed_str());
                    interned.insert(leaked);
                    leaked
                }
            };
            (key, value)
        })
        .collect();
    *LANG.write().unwrap_or_else(|e| e.into_inner()) = Some(table);
}

/// Eternal: what the table was last built from, as a digest of its files.
static LAST_DIGEST: Mutex<Option<u64>> = Mutex::new(None);

/// Each language file, as its id and its bytes, in load order.
type Files = Vec<(String, Vec<u8>)>;

fn parse(files: &Files) -> HashMap<String, String> {
    let mut translations = HashMap::new();
    for (id, bytes) in files {
        // `ClientLanguage.appendFrom`: a file that fails skips only itself.
        match serde_json::from_slice::<HashMap<String, String>>(bytes) {
            Ok(entries) => translations.extend(entries),
            Err(error) => tracing::warn!(%id, %error, "Failed to load translations"),
        }
    }
    translations
}

fn read_files(resources: &dyn ResourceManager) -> Option<Files> {
    let mut namespaces: Vec<String> = match resources.get_namespaces() {
        Ok(namespaces) => namespaces.into_iter().collect(),
        Err(error) => {
            tracing::warn!(%error, "Couldn't list namespaces for translations");
            return None;
        }
    };
    // Vanilla walks a HashSet; a fixed order keeps cross-namespace overrides
    // the same from run to run.
    namespaces.sort_unstable();
    let mut files = Files::new();
    let mut found = false;
    // Eternal: en_us first, then the chosen language over it.
    let chosen = format!("lang/{}.json", language());
    let mut paths = vec![LANG_PATH];
    if chosen != LANG_PATH {
        paths.push(&chosen);
    }
    for path in paths {
        for namespace in &namespaces {
            let Ok(id) = ResourceId::from_parts(namespace, path) else {
                continue;
            };
            let stack = match resources.get_resource_stack(&id) {
                Ok(stack) => stack,
                Err(error) => {
                    tracing::warn!(%id, %error, "Couldn't look up translations");
                    continue;
                }
            };
            found |= !stack.is_empty();
            for resource in stack {
                match resource.content().read_all() {
                    Ok(bytes) => files.push((id.to_string(), bytes)),
                    Err(error) => tracing::warn!(%id, %error, "Failed to load translations"),
                }
            }
        }
    }
    found.then_some(files)
}

pub fn translate(key: &str) -> Option<&'static str> {
    LANG.read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()?
        .get(key)
        .copied()
}

pub fn item_display_name(kind: ItemKind) -> String {
    let bare = kind
        .to_string()
        .strip_prefix("minecraft:")
        .unwrap_or("air")
        .to_string();
    let block_key = format!("block.minecraft.{bare}");
    if let Some(name) = translate(&block_key) {
        return name.to_string();
    }
    let item_key = format!("item.minecraft.{bare}");
    if let Some(name) = translate(&item_key) {
        return name.to_string();
    }
    title_case_snake(&bare)
}

pub fn title_case_snake(s: &str) -> String {
    s.split('_')
        .map(|p| {
            let mut c = p.chars();
            match c.next() {
                Some(first) => first.to_uppercase().chain(c).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use eternal_resources::test_dir::TempDir;
    use eternal_resources::test_util::test_resources;

    use super::{parse, read_files};

    fn read(
        resources: &dyn eternal_resources::ResourceManager,
    ) -> Option<std::collections::HashMap<String, String>> {
        read_files(resources).map(|files| parse(&files))
    }

    fn write(root: &std::path::Path, namespace: &str, body: &str) {
        let lang = root.join(format!("assets/{namespace}/lang"));
        std::fs::create_dir_all(&lang).unwrap();
        std::fs::write(lang.join("en_us.json"), body).unwrap();
    }

    #[test]
    fn nothing_to_read_without_a_file() {
        let dir = TempDir::new().unwrap();
        std::fs::create_dir_all(dir.0.join("assets/minecraft")).unwrap();
        assert_eq!(read(&test_resources(std::slice::from_ref(&dir.0))), None);
    }

    /// A pack's partial file overrides only its own keys; the base keeps the
    /// rest, and a corrupt layer drops only itself.
    #[test]
    fn merges_every_layer_and_namespace() {
        let [base, pack, broken] = [(); 3].map(|()| TempDir::new().unwrap());
        write(&base.0, "minecraft", r#"{"a": "base a", "b": "base b"}"#);
        write(&base.0, "other", r#"{"c": "other c"}"#);
        write(&pack.0, "minecraft", r#"{"b": "pack b"}"#);
        write(&broken.0, "minecraft", "{");
        let roots = [&base, &pack, &broken].map(|dir| dir.0.clone());
        let map = read(&test_resources(&roots)).unwrap();
        assert_eq!(map["a"], "base a");
        assert_eq!(map["b"], "pack b");
        assert_eq!(map["c"], "other c");
    }
}
