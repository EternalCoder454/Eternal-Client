//! Eternal: OptiFine's custom animation files
//! (`assets/<ns>/optifine/anim/**/*.properties`), as its `anim.properties`
//! documentation describes them. Parsing only.

use std::collections::BTreeMap;

/// One frame the file lists: `tile.N` and `duration.N`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameSpec {
    pub tile: u32,
    /// `None`: the file's default duration.
    pub duration: Option<u32>,
}

/// A texture file at `namespace:path` (with `.png`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageRef {
    pub namespace: String,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AnimProps {
    /// The image whose tiles are the frames.
    pub from: ImageRef,
    /// The texture it animates.
    pub to: ImageRef,
    pub x: u32,
    pub y: u32,
    /// The animated rectangle's size; `None` is the whole target.
    pub w: Option<u32>,
    pub h: Option<u32>,
    /// Empty: every tile of `from`, in order.
    pub frames: Vec<FrameSpec>,
    pub default_duration: u32,
    pub interpolate: bool,
    /// Ticks skipped between interpolation steps.
    pub skip: u32,
    pub speed: f32,
}

/// Where a `from` or `to` value points, from the properties file at
/// `namespace:path`.
fn image_ref(namespace: &str, dir: &str, value: &str) -> Option<ImageRef> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let (namespace, name) = match value.split_once(':') {
        Some((ns, name)) => (ns, name),
        None => (namespace, value),
    };
    let name = name.strip_suffix(".png").unwrap_or(name);
    let path = if let Some(rest) = name.strip_prefix("./") {
        if dir.is_empty() {
            rest.to_string()
        } else {
            format!("{dir}/{rest}")
        }
    } else if let Some(rest) = name.strip_prefix("~/") {
        format!("optifine/{rest}")
    } else if let Some(rest) = name.strip_prefix("assets/") {
        // `assets/<ns>/<path>`.
        let (ns, rest) = rest.split_once('/')?;
        return Some(ImageRef {
            namespace: ns.to_string(),
            path: format!("{rest}.png"),
        });
    } else if name.starts_with("textures/")
        || name.starts_with("optifine/")
        || name.starts_with("mcpatcher/")
    {
        name.to_string()
    } else if !name.contains('/') {
        // Next to the properties file.
        if dir.is_empty() {
            name.to_string()
        } else {
            format!("{dir}/{name}")
        }
    } else {
        // A texture name such as `block/stone`.
        format!("textures/{name}")
    };
    Some(ImageRef {
        namespace: namespace.to_string(),
        path: format!("{path}.png"),
    })
}

fn number(values: &BTreeMap<String, String>, key: &str) -> Option<u32> {
    values.get(key)?.trim().parse().ok()
}

fn flag(values: &BTreeMap<String, String>, key: &str) -> bool {
    values
        .get(key)
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"))
}

/// Parses the properties file at `namespace:path`. `None` without a `from`
/// and a `to`.
pub fn parse(namespace: &str, path: &str, text: &str) -> Option<AnimProps> {
    let mut values = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            values.insert(key.trim().to_string(), value.trim().to_string());
        }
    }
    let dir = path.rsplit_once('/').map_or("", |(dir, _)| dir);
    let from = image_ref(namespace, dir, values.get("from")?)?;
    let to = image_ref(namespace, dir, values.get("to")?)?;

    let default_duration = number(&values, "duration").filter(|&d| d > 0).unwrap_or(1);
    let indices: Vec<u32> = values
        .keys()
        .filter_map(|key| {
            key.strip_prefix("tile.")
                .or_else(|| key.strip_prefix("duration."))
                .and_then(|n| n.parse().ok())
        })
        .collect();
    let frames = match indices.iter().max() {
        // A frame with no `tile.N` shows tile N.
        Some(&last) if last < 4096 => (0..=last)
            .map(|n| FrameSpec {
                tile: number(&values, &format!("tile.{n}")).unwrap_or(n),
                duration: number(&values, &format!("duration.{n}")).filter(|&d| d > 0),
            })
            .collect(),
        _ => Vec::new(),
    };
    let size = |key| number(&values, key).filter(|&n| n > 0);
    Some(AnimProps {
        from,
        to,
        x: number(&values, "x").unwrap_or(0),
        y: number(&values, "y").unwrap_or(0),
        w: size("w"),
        h: size("h"),
        frames,
        default_duration,
        interpolate: flag(&values, "interpolate"),
        skip: number(&values, "skip").unwrap_or(0).min(1000),
        speed: values
            .get("speed")
            .and_then(|v| v.trim().parse::<f32>().ok())
            .filter(|s| s.is_finite() && *s > 0.0)
            .unwrap_or(1.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(ns: &str, path: &str) -> ImageRef {
        ImageRef {
            namespace: ns.into(),
            path: path.into(),
        }
    }

    #[test]
    fn parses_a_full_file() {
        let text = "# fire\nfrom=./fire.png\nto=textures/block/stone.png\nx=2\ny=4\nw=8\nh=8\n\
                    duration=3\ntile.0=1\nduration.0=5\ntile.1=0\ninterpolate=true\nskip=1\nspeed=2.5";
        let p = parse("minecraft", "optifine/anim/fire/fire.properties", text).unwrap();
        assert_eq!(p.from, r("minecraft", "optifine/anim/fire/fire.png"));
        assert_eq!(p.to, r("minecraft", "textures/block/stone.png"));
        assert_eq!((p.x, p.y, p.w, p.h), (2, 4, Some(8), Some(8)));
        assert_eq!(p.default_duration, 3);
        assert_eq!(
            p.frames,
            vec![
                FrameSpec {
                    tile: 1,
                    duration: Some(5)
                },
                FrameSpec {
                    tile: 0,
                    duration: None
                }
            ]
        );
        assert!(p.interpolate);
        assert_eq!(p.skip, 1);
        assert_eq!(p.speed, 2.5);
    }

    #[test]
    fn defaults() {
        let p = parse(
            "minecraft",
            "optifine/anim/a.properties",
            "from=a\nto=block/dirt",
        )
        .unwrap();
        assert_eq!(p.from, r("minecraft", "optifine/anim/a.png"));
        assert_eq!(p.to, r("minecraft", "textures/block/dirt.png"));
        assert_eq!((p.x, p.y, p.w, p.h), (0, 0, None, None));
        assert!(p.frames.is_empty());
        assert_eq!((p.default_duration, p.interpolate, p.skip), (1, false, 0));
        assert_eq!(p.speed, 1.0);
    }

    #[test]
    fn path_forms() {
        let at = |v: &str| image_ref("mod", "optifine/anim/x", v).unwrap();
        assert_eq!(at("~/anim/y.png"), r("mod", "optifine/anim/y.png"));
        assert_eq!(at("other:textures/gui/a"), r("other", "textures/gui/a.png"));
        assert_eq!(
            at("assets/minecraft/textures/entity/pig/pig.png"),
            r("minecraft", "textures/entity/pig/pig.png")
        );
        assert_eq!(at("textures/gui/a.png"), r("mod", "textures/gui/a.png"));
        assert!(image_ref("mod", "", "  ").is_none());
    }

    #[test]
    fn missing_from_or_to_is_none() {
        assert!(parse("minecraft", "a.properties", "from=a").is_none());
        assert!(parse("minecraft", "a.properties", "to=a").is_none());
    }

    #[test]
    fn duration_only_frames_show_their_own_index() {
        let p = parse("minecraft", "a.properties", "from=a\nto=b\nduration.2=4").unwrap();
        let tiles: Vec<_> = p.frames.iter().map(|f| f.tile).collect();
        assert_eq!(tiles, [0, 1, 2]);
        assert_eq!(p.frames[2].duration, Some(4));
    }
}
