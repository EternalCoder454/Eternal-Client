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
    // Eternal: English text to its key, from the `en_us` files alone, for
    // `ui` to find Eternal's labels in the chosen language.
    let english = english_index(&parse(
        &files
            .iter()
            .filter(|(id, _)| id.ends_with(LANG_PATH))
            .cloned()
            .collect(),
    ));
    *ENGLISH.write().unwrap_or_else(|e| e.into_inner()) = english;
    UI_CACHE.lock().unwrap_or_else(|e| e.into_inner()).clear();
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
        // Eternal: a byte-order mark (Windows Notepad) is skipped, as Gson
        // does.
        let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        match read_entries(bytes) {
            Ok(entries) => translations.extend(entries),
            Err(error) => tracing::warn!(%id, %error, "Failed to load translations"),
        }
    }
    translations
}

/// Vanilla `Language.loadFromJson`: any primitive value is its text
/// (`GsonHelper.convertToString`; a number failed the whole file here), and
/// `%d`/`%.1f`-style specifiers become `%s` (`UNSUPPORTED_FORMAT_PATTERN`),
/// which they showed raw.
fn read_entries(bytes: &[u8]) -> Result<HashMap<String, String>, String> {
    let map: serde_json::Map<String, serde_json::Value> =
        serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    map.into_iter()
        .map(|(key, value)| {
            let text = match value {
                serde_json::Value::String(s) => s,
                serde_json::Value::Number(n) => n.to_string(),
                serde_json::Value::Bool(b) => b.to_string(),
                _ => return Err(format!("{key} isn't a string")),
            };
            Ok((key, normalize_specifiers(&text)))
        })
        .collect()
}

/// `%(\d+\$)?[\d.]*[df]` replaced with `%$1s`, left to right.
fn normalize_specifiers(text: &str) -> String {
    if !text.contains('%') {
        return text.to_owned();
    }
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'%' {
            i += 1;
            continue;
        }
        let digits_end = (i + 1..bytes.len())
            .find(|&j| !bytes[j].is_ascii_digit())
            .unwrap_or(bytes.len());
        let (index, mut j) = if digits_end > i + 1 && bytes.get(digits_end) == Some(&b'$') {
            (&text[i + 1..=digits_end], digits_end + 1)
        } else {
            ("", i + 1)
        };
        while j < bytes.len() && (bytes[j].is_ascii_digit() || bytes[j] == b'.') {
            j += 1;
        }
        if matches!(bytes.get(j), Some(b'd' | b'f')) {
            out.push_str(&text[copied..i]);
            out.push('%');
            out.push_str(index);
            out.push('s');
            copied = j + 1;
            i = j + 1;
        } else {
            i += 1;
        }
    }
    out.push_str(&text[copied..]);
    out
}

#[cfg(test)]
mod format_tests {
    use super::*;

    #[test]
    fn number_specifiers_become_strings_and_primitives_load() {
        assert_eq!(
            normalize_specifiers("%d of %2$.1f, 100%"),
            "%s of %2$s, 100%"
        );
        assert_eq!(normalize_specifiers("%s stays, %% too"), "%s stays, %% too");
        let entries = read_entries(br#"{"a": 3, "b": "x %d", "c": true}"#).unwrap();
        assert_eq!(entries["a"], "3");
        assert_eq!(entries["b"], "x %s");
        assert_eq!(entries["c"], "true");
        assert!(read_entries(br#"{"a": [1]}"#).is_err());
    }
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

/// Eternal: English text to its key, for [`ui`].
static ENGLISH: LazyLock<RwLock<HashMap<String, String>>> = LazyLock::new(Default::default);

/// Eternal: [`ui`]'s answers since the last load.
static UI_CACHE: LazyLock<Mutex<HashMap<&'static str, &'static str>>> =
    LazyLock::new(Default::default);

/// Keys an English string is looked up by, most preferred first: the menus'
/// own wording before an item's or an advancement's.
fn key_rank(key: &str) -> u8 {
    const PREFERRED: [&str; 7] = [
        "options.",
        "menu.",
        "gui.",
        "controls.",
        "key.",
        "selectWorld.",
        "multiplayer.",
    ];
    PREFERRED
        .iter()
        .position(|p| key.starts_with(p))
        .map_or(u8::MAX, |i| i as u8)
}

fn english_index(english: &HashMap<String, String>) -> HashMap<String, String> {
    let mut index: HashMap<String, String> = HashMap::new();
    for (key, value) in english {
        // Only plain labels: no format arguments.
        if value.contains('%') || value.is_empty() {
            continue;
        }
        match index.get(value) {
            Some(existing)
                if (key_rank(existing), existing.as_str()) <= (key_rank(key), key.as_str()) => {}
            _ => {
                index.insert(value.clone(), key.clone());
            }
        }
    }
    index
}

/// Eternal: an Eternal menu label, `english`, in the chosen language.
///
/// A language file entry keyed by the English text itself wins (Eternal's
/// own strings, which a resource pack can translate under any namespace);
/// else the vanilla key whose English is the same text, so a label that
/// reads like vanilla's reads as vanilla's does in every language. A
/// trailing `:` or `...` is kept outside the lookup. Untranslated text
/// comes back as it is.
pub fn ui(english: &'static str) -> &'static str {
    if english.is_empty() || language() == "en_us" && !has_override(english) {
        return english;
    }
    let mut cache = UI_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(found) = cache.get(english) {
        return found;
    }
    let found = ui_uncached(english).map_or(english, |text| {
        let mut interned = INTERNED.lock().unwrap_or_else(|e| e.into_inner());
        match interned.get(text.as_str()) {
            Some(existing) => *existing,
            None => {
                let leaked: &'static str = Box::leak(text.into_boxed_str());
                interned.insert(leaked);
                leaked
            }
        }
    });
    cache.insert(english, found);
    found
}

/// Eternal: [`ui`] for a label built at runtime (`Name: value` rows): the
/// text itself while the language is English and nothing overrides it.
pub fn ui_str(english: &str) -> std::borrow::Cow<'_, str> {
    let english_only = LANGUAGE
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_str()
        .is_empty_or_english();
    if english.is_empty() || english_only && !has_override(english) {
        return std::borrow::Cow::Borrowed(english);
    }
    ui_uncached(english).map_or(std::borrow::Cow::Borrowed(english), std::borrow::Cow::Owned)
}

trait EnglishCode {
    fn is_empty_or_english(&self) -> bool;
}

impl EnglishCode for str {
    fn is_empty_or_english(&self) -> bool {
        self.is_empty() || self == "en_us"
    }
}

fn has_override(english: &str) -> bool {
    translate(english).is_some()
}

fn ui_uncached(english: &str) -> Option<String> {
    if let Some(own) = translate(english) {
        return Some(own.to_owned());
    }
    let index = ENGLISH.read().unwrap_or_else(|e| e.into_inner());
    let found = |text: &str| index.get(text).and_then(|key| translate(key));
    if let Some(text) = found(english) {
        return (text != english).then(|| text.to_owned());
    }
    // `Name:` or `Name...` as vanilla words `Name`.
    if let Some((stem, suffix)) = [": ", ":", "...", "\u{2026}"]
        .iter()
        .find_map(|suffix| english.strip_suffix(suffix).map(|stem| (stem, *suffix)))
        && let Some(text) = found(stem)
    {
        return Some(format!("{text}{suffix}"));
    }
    // `Name` as vanilla words `Name...` (a row that drops its dots).
    let dotted = found(&format!("{english}..."))?;
    Some(
        dotted
            .strip_suffix("...")
            .or_else(|| dotted.strip_suffix('\u{2026}'))
            .unwrap_or(dotted)
            .to_owned(),
    )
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

#[cfg(test)]
mod ui_tests {
    use super::*;

    #[test]
    fn menu_wording_wins_over_other_keys() {
        let english: HashMap<String, String> = [
            ("item.minecraft.done", "Done"),
            ("gui.done", "Done"),
            ("options.fov", "FOV"),
            ("chat.type.text", "<%s> %s"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        let index = english_index(&english);
        assert_eq!(index["Done"], "gui.done");
        assert_eq!(index["FOV"], "options.fov");
        assert!(!index.contains_key("<%s> %s"));
    }
}
