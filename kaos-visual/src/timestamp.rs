//! Display instants in the local machine's timezone; persisted times stay UTC.

pub(crate) fn millis(at: u64) -> String {
    seconds(at / 1_000)
}

pub(crate) fn seconds(at: u64) -> String {
    if at == 0 {
        return "Time not recorded".into();
    }
    local(at).unwrap_or_else(|| "Local time unavailable".into())
}

#[cfg(any(unix, windows))]
fn local(at: u64) -> Option<String> {
    let value: libc::time_t = at.try_into().ok()?;
    let mut result = std::mem::MaybeUninit::<libc::tm>::uninit();
    // These reentrant OS/CRT functions fill our own tm buffer and apply the
    // timezone rules for this instant, including historical daylight saving.
    #[cfg(unix)]
    let success = unsafe { !libc::localtime_r(&value, result.as_mut_ptr()).is_null() };
    #[cfg(windows)]
    let success = unsafe { libc::localtime_s(result.as_mut_ptr(), &value) == 0 };
    if !success {
        return None;
    }
    // The successful conversion initialized every field we use below.
    let time = unsafe { result.assume_init() };
    let year = time.tm_year.checked_add(1900)?;
    if !(1..=9999).contains(&year) {
        return None;
    }
    Some(format!(
        "{year:04}-{:02}-{:02} {:02}:{:02}:{:02} local",
        time.tm_mon + 1,
        time.tm_mday,
        time.tm_hour,
        time.tm_min,
        time.tm_sec
    ))
}

#[cfg(not(any(unix, windows)))]
fn local(_: u64) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(unix)]
    fn timestamps_use_local_dates_offsets_and_daylight_saving() {
        const CHILD: &str = "KAOS_TIMESTAMP_EXPECTED";
        if let Ok(expected) = std::env::var(CHILD) {
            let at = std::env::var("KAOS_TIMESTAMP_AT").unwrap().parse().unwrap();
            assert_eq!(seconds(at), expected);
            assert_eq!(millis(at * 1000 + 999), expected);
            assert_eq!(seconds(0), "Time not recorded");
            assert_eq!(seconds(u64::MAX), "Local time unavailable");
            return;
        }
        for (zone, at, expected) in [
            ("UTC0", 1704067200u64, "2024-01-01 00:00:00 local"),
            (
                "America/Montevideo",
                1704067200,
                "2023-12-31 21:00:00 local",
            ),
            ("Asia/Kolkata", 1704067200, "2024-01-01 05:30:00 local"),
            ("America/New_York", 1704067200, "2023-12-31 19:00:00 local"),
            ("America/New_York", 1719792000, "2024-06-30 20:00:00 local"),
        ] {
            // Set TZ before a new process starts; never mutate a running
            // multithreaded test process's environment or timezone state.
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "timestamp::tests::timestamps_use_local_dates_offsets_and_daylight_saving",
                    "--nocapture",
                ])
                .env("TZ", zone)
                .env(CHILD, expected)
                .env("KAOS_TIMESTAMP_AT", at.to_string())
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{zone}: {} {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}
