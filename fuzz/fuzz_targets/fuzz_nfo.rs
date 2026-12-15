#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        let _ = mbl_metadata::parse_nfo(s);
        let _ = mbl_metadata::parse_nfo_for(s, "SE");
        let _ = mbl_metadata::trailer_link(s);
        let _ = mbl_metadata::parse_episode_nfo(s, Some(1), Some(2), "US");
    }
});
