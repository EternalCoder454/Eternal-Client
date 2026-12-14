//! How loud a speaker is at a distance. The server only forwards voices
//! within range, so the client scales what arrives (OpenAL does the same
//! with a linear distance model on the speaker's source).

/// Linear falloff: full volume at the speaker, silent at `max`.
pub fn gain(distance: f32, max: f32) -> f32 {
    if max <= 0.0 {
        return 0.0;
    }
    (1.0 - distance / max).clamp(0.0, 1.0)
}

/// Whispering carries half as far.
pub fn whisper_range(range: f32) -> f32 {
    range * 0.5
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_falloff() {
        assert_eq!(gain(0.0, 48.0), 1.0);
        assert!((gain(24.0, 48.0) - 0.5).abs() < 1e-6);
        assert_eq!(gain(48.0, 48.0), 0.0);
        assert_eq!(gain(100.0, 48.0), 0.0);
        assert_eq!(gain(1.0, 0.0), 0.0);
        assert_eq!(whisper_range(48.0), 24.0);
    }
}
