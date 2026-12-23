//! A pull request's id, `owner/name#number`, as typed or passed on the
//! command line. Anything accepted prints as text that parses back to the
//! same id.
#![no_main]

use libfuzzer_sys::fuzz_target;
use revu_kernel::PullRequestRef;

fuzz_target!(|text: &str| {
    if let Ok(id) = text.parse::<PullRequestRef>() {
        let shown = id.to_string();
        let again: PullRequestRef = shown.parse().expect("an id prints as text that parses");
        assert_eq!(again, id, "{shown:?}");
    }
});
