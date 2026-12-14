//! Eternal: reconnecting from the Disconnected screen. After losing a
//! multiplayer connection it counts down and joins the same server again,
//! as the last join did; Cancel stops the count, and Reconnect joins at
//! once. A join that failed only offers Reconnect. Three
//! automatic tries in a row is the most, so a server that keeps refusing
//! isn't hammered.

use std::time::{Duration, Instant};

use crate::ui::server_list::JoinedServer;

/// How long the count runs.
const COUNTDOWN: Duration = Duration::from_secs(5);
/// The most automatic tries before the count stops starting.
const MAX_TRIES: u32 = 3;
/// Tries further apart than this start the tally again.
const TRIES_RESET: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(super) struct Reconnect {
    /// The last multiplayer join: the server, as whom, and its protocol.
    last: Option<(JoinedServer, String, Option<i32>)>,
    deadline: Option<Instant>,
    tries: u32,
    last_try: Option<Instant>,
    /// Set as a reconnect joins, so remembering it doesn't reset the tally.
    joining: bool,
}

/// What the screen shows for reconnecting.
pub(super) enum ReconnectView {
    /// Nothing to reconnect to.
    None,
    /// A Reconnect button.
    Idle,
    /// Counting: seconds left, rounded up.
    Counting(u64),
}

impl Reconnect {
    /// A join starts; a player's own join starts the tally again.
    pub(super) fn remember(
        &mut self,
        server: &JoinedServer,
        username: &str,
        protocol: Option<i32>,
    ) {
        self.last = Some((server.clone(), username.to_owned(), protocol));
        if !std::mem::take(&mut self.joining) {
            self.tries = 0;
        }
    }

    /// A multiplayer disconnect: the count starts if tries remain.
    pub(super) fn disconnected(&mut self, now: Instant) {
        if self.last_try.is_some_and(|t| now - t > TRIES_RESET) {
            self.tries = 0;
        }
        self.deadline = (self.last.is_some() && self.tries < MAX_TRIES).then(|| now + COUNTDOWN);
    }

    pub(super) fn cancel(&mut self) {
        self.deadline = None;
    }

    pub(super) fn view(&self, now: Instant) -> ReconnectView {
        match (&self.last, self.deadline) {
            (None, _) => ReconnectView::None,
            (Some(_), None) => ReconnectView::Idle,
            (Some(_), Some(deadline)) => ReconnectView::Counting(
                deadline.saturating_duration_since(now).as_secs_f32().ceil() as u64,
            ),
        }
    }

    /// The join to make now: the count ran out, or `pressed` Reconnect.
    pub(super) fn due(
        &mut self,
        now: Instant,
        pressed: bool,
    ) -> Option<(JoinedServer, String, Option<i32>)> {
        let expired = self.deadline.is_some_and(|d| now >= d);
        if !pressed && !expired {
            return None;
        }
        self.deadline = None;
        if expired && !pressed {
            self.tries += 1;
        }
        self.last_try = Some(now);
        self.joining = true;
        self.last.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::server_list::ServerPackStatus;

    fn server() -> JoinedServer {
        JoinedServer {
            name: "A".into(),
            address: "a.example".into(),
            pack_status: ServerPackStatus::Prompt,
            accepted_code_of_conduct: None,
        }
    }

    #[test]
    fn counts_down_then_stops_after_three_tries() {
        let mut r = Reconnect::default();
        let t = Instant::now();
        r.remember(&server(), "p", None);
        for i in 0..MAX_TRIES {
            let at = t + Duration::from_secs(u64::from(i) * 10);
            r.disconnected(at);
            assert!(matches!(r.view(at), ReconnectView::Counting(5)));
            assert!(r.due(at, false).is_none());
            let join = r
                .due(at + COUNTDOWN, false)
                .expect("joins once the count ends");
            r.remember(&join.0, &join.1, join.2);
        }
        r.disconnected(t + Duration::from_secs(40));
        assert!(matches!(r.view(t), ReconnectView::Idle));
        // Long after, the tally starts again.
        r.disconnected(t + Duration::from_secs(200));
        assert!(matches!(
            r.view(t + Duration::from_secs(200)),
            ReconnectView::Counting(_)
        ));
    }

    #[test]
    fn cancel_stops_the_count_and_reconnect_still_joins() {
        let mut r = Reconnect::default();
        let t = Instant::now();
        r.remember(&server(), "p", None);
        r.disconnected(t);
        r.cancel();
        assert!(r.due(t + COUNTDOWN * 2, false).is_none());
        assert!(r.due(t, true).is_some());
    }
}
