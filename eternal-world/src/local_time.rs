//! Eternal: the local time of day, for dates shown or used in the game.
//!
//! `time`'s `now_local` and `current_local_offset` refuse on Linux once a
//! process has more than one thread (reading the zone isn't thread-safe in
//! libc), so screenshots, saves' dates, splashes and the Christmas chest
//! fell back to UTC there. `chrono` reads the zone itself.

use chrono::{Local, Offset, TimeZone};

/// Now, in the system's time zone (UTC if it can't be read).
pub fn now() -> time::OffsetDateTime {
    let utc = time::OffsetDateTime::now_utc();
    offset_at(utc.unix_timestamp()).map_or(utc, |offset| utc.to_offset(offset))
}

/// The system zone's offset at `unix_secs` (daylight saving included).
pub fn offset_at(unix_secs: i64) -> Option<time::UtcOffset> {
    let secs = Local
        .timestamp_opt(unix_secs, 0)
        .single()?
        .offset()
        .fix()
        .local_minus_utc();
    time::UtcOffset::from_whole_seconds(secs).ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn works_with_other_threads_running() {
        let worker =
            std::thread::spawn(|| std::thread::sleep(std::time::Duration::from_millis(200)));
        let now = super::now();
        assert!(now.year() >= 2024);
        assert_eq!(
            now.offset().whole_seconds(),
            chrono::Local::now().offset().local_minus_utc()
        );
        worker.join().unwrap();
    }
}
