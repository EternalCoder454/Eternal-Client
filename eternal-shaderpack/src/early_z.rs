//! Eternal: a pack fragment shader marked `EarlyFragmentTests`, for solid
//! terrain. A pack's terrain shader discards for its alpha test, which turns
//! the GPU's early depth test off: every solid fragment is shaded before the
//! depth test throws the hidden ones away. Solid blocks' textures are opaque
//! and their alpha reference is 0, so the discard never fires for them, and
//! testing depth first only skips work.

/// SPIR-V opcodes and enums this patch reads or writes.
const OP_CAPABILITY: u32 = 17;
const OP_EXTENSION: u32 = 10;
const OP_EXT_INST_IMPORT: u32 = 11;
const OP_MEMORY_MODEL: u32 = 14;
const OP_ENTRY_POINT: u32 = 15;
const OP_EXECUTION_MODE: u32 = 16;
const OP_EXECUTION_MODE_ID: u32 = 331;
const OP_DECORATE: u32 = 71;
const EXECUTION_MODEL_FRAGMENT: u32 = 4;
const MODE_EARLY_FRAGMENT_TESTS: u32 = 9;
const DECORATION_BUILT_IN: u32 = 11;
const BUILT_IN_FRAG_DEPTH: u32 = 22;
const HEADER_WORDS: usize = 5;

/// `words` with `OpExecutionMode <fragment entry> EarlyFragmentTests` added;
/// `None` when it can't be: no fragment entry point, malformed words, or a
/// shader that writes `gl_FragDepth` (early tests would ignore it).
pub fn with_early_fragment_tests(words: &[u32]) -> Option<Vec<u32>> {
    let mut entry = None;
    // Where the new mode goes: after the module's entry points and modes.
    let mut insert_at = None;
    let mut in_header = true;
    let mut i = HEADER_WORDS;
    while i < words.len() {
        let count = (words[i] >> 16) as usize;
        let opcode = words[i] & 0xffff;
        if count == 0 || i + count > words.len() {
            return None;
        }
        let operands = &words[i + 1..i + count];
        match opcode {
            OP_ENTRY_POINT if operands.first() == Some(&EXECUTION_MODEL_FRAGMENT) => {
                entry = Some(*operands.get(1)?);
            }
            OP_EXECUTION_MODE
                if operands.get(1) == Some(&MODE_EARLY_FRAGMENT_TESTS)
                    && operands.first() == entry.as_ref() =>
            {
                return Some(words.to_vec()); // already marked
            }
            OP_DECORATE
                if operands.get(1..3) == Some(&[DECORATION_BUILT_IN, BUILT_IN_FRAG_DEPTH]) =>
            {
                return None;
            }
            _ => {}
        }
        if in_header {
            match opcode {
                OP_ENTRY_POINT | OP_EXECUTION_MODE | OP_EXECUTION_MODE_ID => {
                    insert_at = Some(i + count);
                }
                OP_CAPABILITY | OP_EXTENSION | OP_EXT_INST_IMPORT | OP_MEMORY_MODEL => {}
                _ => in_header = false,
            }
        }
        i += count;
    }
    let (entry, at) = (entry?, insert_at?);
    let mut out = Vec::with_capacity(words.len() + 3);
    out.extend_from_slice(&words[..at]);
    out.extend_from_slice(&[
        (3 << 16) | OP_EXECUTION_MODE,
        entry,
        MODE_EARLY_FRAGMENT_TESTS,
    ]);
    out.extend_from_slice(&words[at..]);
    Some(out)
}

/// Whether every `discard` in `fragment` (translated GLSL) is an alpha test:
/// its `if` reads an alpha (`.a`, `alpha`). Early depth tests write depth for
/// fragments the shader then discards, so a solid-terrain discard on other
/// grounds (Complementary's `DH_BLENDING` dithers the chunks out near `far`
/// to show distant terrain behind them) would leave holes that keep their
/// depth. Those programs keep the ordinary late test.
pub fn discards_only_for_alpha(fragment: &str) -> bool {
    classify_discards(fragment) == Discards::AlphaOnly
}

/// Eternal: what a fragment shader's `discard`s test, for whether its copy
/// with early depth tests may draw ([`classify_discards`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Discards {
    /// Alpha tests only: the early copy draws everywhere.
    AlphaOnly,
    /// Alpha tests and fades by distance (a condition reading `fog`, `far`,
    /// a `fade` or the distant-terrain distance). Complementary's two:
    /// `DH_BLENDING` dithers chunks out as `exp(-3 (d / far)^16)`, which
    /// discards almost nothing within 0.4 `far`, and its snow flicker fix
    /// (`snowFadeOut`) none within 32 blocks. The early copy draws the
    /// sections within both and the program itself the rest
    /// (`chunk::buffer::Band`, [`fade_split`]).
    DistanceFade,
    /// Any other test: the program alone draws.
    Other,
}

/// Eternal: the most blocks from the eye the near band reaches, for fades
/// that start at a fixed distance (Complementary's snow fix: 32).
pub const FADE_SPLIT_BLOCKS: f32 = 32.0;

/// Eternal: the near band's reach for a pack whose `far` is `far` blocks.
pub fn fade_split(far: f32) -> f32 {
    (far * 0.4).min(FADE_SPLIT_BLOCKS)
}

/// Classifies every `discard` in `fragment` (translated GLSL) by the `if`
/// that guards it, within its statement.
pub fn classify_discards(fragment: &str) -> Discards {
    let mut kind = Discards::AlphaOnly;
    let mut rest = fragment;
    let mut before_len = 0;
    let is_word = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
    while let Some(at) = rest.find("discard") {
        let abs = before_len + at;
        let prev = fragment[..abs].chars().next_back();
        let next = fragment[abs + "discard".len()..].chars().next();
        if !is_word(prev) && !is_word(next) {
            // The condition: from the nearest `if` back from the discard,
            // within its statement.
            let head = &fragment[..abs];
            let start = head.rfind([';', '{', '}']).map_or(0, |i| i + 1);
            let statement = &head[start..];
            let Some(cond) = statement.find("if").map(|i| &statement[i..]) else {
                return Discards::Other;
            };
            let lower = cond.to_ascii_lowercase();
            let reads_alpha = lower.contains("alpha")
                || cond
                    .match_indices(".a")
                    .any(|(i, _)| !is_word(cond[i + 2..].chars().next()));
            let reads_word = |word: &str| {
                lower.match_indices(word).any(|(i, _)| {
                    !is_word(lower[..i].chars().next_back())
                        && !is_word(lower[i + word.len()..].chars().next())
                })
            };
            let fades = lower.contains("fog")
                || lower.contains("fade")
                || reads_word("far")
                || lower.contains("dhrenderdistance");
            if fades && !reads_alpha {
                kind = Discards::DistanceFade;
            } else if !reads_alpha {
                return Discards::Other;
            }
        }
        before_len = abs + "discard".len();
        rest = &fragment[before_len..];
    }
    kind
}

#[cfg(test)]
mod tests {
    #[test]
    fn alpha_discards_keep_early_tests_others_do_not() {
        use super::discards_only_for_alpha as ok;
        assert!(ok("void main() { if (color.a <= 0.00001) discard; }"));
        assert!(ok(
            "    if (pomme_layer_alpha > 0.0 && !(c.a > pomme_layer_alpha)) discard;\n"
        ));
        assert!(ok("void main() { gl_FragData[0] = vec4(1.0); }"));
        assert!(!ok(
            "void main() { if (color.a < 0.1) discard; if (newDither > fog) discard; }"
        ));
        assert!(!ok("void main() { if (x) { discard; } }"));
        // `.ab` is no alpha read.
        assert!(!ok("void main() { if (v.ab.x > 0.5) discard; }"));
    }

    #[test]
    fn a_fade_by_distance_is_told_apart() {
        use super::{Discards, classify_discards as kind};
        assert_eq!(kind("if (c.a < 0.1) discard;"), Discards::AlphaOnly);
        assert_eq!(
            kind("if (c.a < 0.1) discard; if (newDither > fog) discard;"),
            Discards::DistanceFade
        );
        assert_eq!(kind("if (d > far * 0.9) discard;"), Discards::DistanceFade);
        assert_eq!(
            kind("if (dither + 0.01 < snowFadeOut) discard;"),
            Discards::DistanceFade
        );
        // `farm` is no `far`, and an unrelated test still rules it out.
        assert_eq!(kind("if (farm > 1.0) discard;"), Discards::Other);
        assert_eq!(
            kind("if (newDither > fog) discard; if (x) { discard; }"),
            Discards::Other
        );
    }

    use super::*;
    use crate::glsl::compile::{ShaderStage, compile};

    fn modes(words: &[u32]) -> Vec<u32> {
        let mut found = Vec::new();
        let mut i = HEADER_WORDS;
        while i < words.len() {
            let count = (words[i] >> 16) as usize;
            if words[i] & 0xffff == OP_EXECUTION_MODE {
                found.push(words[i + 2]);
            }
            i += count;
        }
        found
    }

    #[test]
    fn a_discarding_shader_gets_early_tests() {
        let words = compile(
            ShaderStage::Fragment,
            "#version 450\nlayout(location = 0) out vec4 c;\nlayout(location = 0) in vec4 v;\n\
             void main() { if (v.a < 0.5) discard; c = v; }\n",
        )
        .unwrap();
        assert!(!modes(&words).contains(&MODE_EARLY_FRAGMENT_TESTS));
        let patched = with_early_fragment_tests(&words).unwrap();
        assert_eq!(patched.len(), words.len() + 3);
        assert!(modes(&patched).contains(&MODE_EARLY_FRAGMENT_TESTS));
        // Patching twice changes nothing more.
        assert_eq!(with_early_fragment_tests(&patched).unwrap(), patched);
    }

    #[test]
    fn a_depth_writing_shader_is_left_alone() {
        let words = compile(
            ShaderStage::Fragment,
            "#version 450\nlayout(location = 0) out vec4 c;\n\
             void main() { c = vec4(1.0); gl_FragDepth = 0.5; }\n",
        )
        .unwrap();
        assert_eq!(with_early_fragment_tests(&words), None);
    }

    #[test]
    fn malformed_words_are_refused() {
        assert_eq!(
            with_early_fragment_tests(&[0x0723_0203, 0, 0, 0, 0, 0]),
            None
        );
    }
}
