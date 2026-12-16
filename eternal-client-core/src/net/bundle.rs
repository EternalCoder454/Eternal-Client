//! Eternal: vanilla's `PacketBundlePacker`. Packets between two
//! `bundle_delimiter`s reach the game thread as one unit, so a spawn, its
//! metadata and its equipment apply in the same frame with no render between
//! them. A bundle whose end hasn't arrived yet waits, whole, for the next
//! frame.

use std::collections::VecDeque;

/// Splits a stream of events into ordinary events and whole bundles.
pub struct BundleAssembler<E> {
    /// Events of an open bundle, waiting for its closing delimiter.
    partial: Option<Vec<E>>,
    /// Events released for the game thread; a whole bundle goes in at once.
    ready: VecDeque<E>,
}

impl<E> Default for BundleAssembler<E> {
    fn default() -> Self {
        Self {
            partial: None,
            ready: VecDeque::new(),
        }
    }
}

impl<E> BundleAssembler<E> {
    /// Whether events are queued that must apply this frame regardless of the
    /// frame's packet budget (they're the rest of a bundle).
    pub fn has_ready(&self) -> bool {
        !self.ready.is_empty()
    }

    /// The next event to apply. `pull` supplies raw events from the channel
    /// and `is_delimiter` recognises `bundle_delimiter`.
    pub fn next(
        &mut self,
        mut pull: impl FnMut() -> Option<E>,
        is_delimiter: impl Fn(&E) -> bool,
    ) -> Option<E> {
        if let Some(event) = self.ready.pop_front() {
            return Some(event);
        }
        loop {
            let event = pull()?;
            match &mut self.partial {
                Some(open) if is_delimiter(&event) => {
                    self.ready.extend(open.drain(..));
                    self.partial = None;
                    if let Some(first) = self.ready.pop_front() {
                        return Some(first);
                    }
                    // An empty bundle: carry on with the next event.
                }
                Some(open) => open.push(event),
                None if is_delimiter(&event) => self.partial = Some(Vec::new()),
                None => return Some(event),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq)]
    enum E {
        Delim,
        P(u32),
    }

    fn run(input: Vec<E>, a: &mut BundleAssembler<E>) -> Vec<E> {
        let mut q: VecDeque<E> = input.into();
        let mut out = Vec::new();
        while let Some(e) = a.next(|| q.pop_front(), |e| *e == E::Delim) {
            out.push(e);
        }
        out
    }

    #[test]
    fn a_bundle_is_released_whole_and_delimiters_vanish() {
        let mut a = BundleAssembler::default();
        let out = run(
            vec![E::P(1), E::Delim, E::P(2), E::P(3), E::Delim, E::P(4)],
            &mut a,
        );
        assert_eq!(out, vec![E::P(1), E::P(2), E::P(3), E::P(4)]);
    }

    #[test]
    fn nothing_of_an_open_bundle_applies_until_it_closes() {
        let mut a = BundleAssembler::default();
        assert_eq!(run(vec![E::P(1), E::Delim, E::P(2)], &mut a), vec![E::P(1)]);
        // The rest arrives next frame; P(2) comes out only with the close.
        assert_eq!(run(vec![E::P(3)], &mut a), vec![]);
        assert_eq!(
            run(vec![E::Delim, E::P(5)], &mut a),
            vec![E::P(2), E::P(3), E::P(5)]
        );
    }

    #[test]
    fn ready_events_survive_a_frame_boundary() {
        let mut a = BundleAssembler::default();
        let mut q: VecDeque<E> = vec![E::Delim, E::P(1), E::P(2), E::Delim].into();
        assert_eq!(a.next(|| q.pop_front(), |e| *e == E::Delim), Some(E::P(1)));
        assert!(a.has_ready());
        assert_eq!(a.next(|| None, |e| *e == E::Delim), Some(E::P(2)));
        assert!(!a.has_ready());
    }
}
