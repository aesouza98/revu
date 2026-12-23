//! A link from GitHub data, written by other people, before revu hands it
//! to the browser. Anything accepted is https on the expected host, with no
//! credentials or port, and is accepted again as it prints.
#![no_main]

use libfuzzer_sys::fuzz_target;
use revu_kernel::WebUrl;

const HOST: &str = "github.com";

fuzz_target!(|text: &str| {
    let Ok(link) = WebUrl::parse(text, HOST) else {
        return;
    };
    let url = url::Url::parse(link.as_str()).expect("an accepted link parses");
    assert_eq!(url.scheme(), "https", "{text:?}");
    assert!(
        url.host_str().is_some_and(|h| h.eq_ignore_ascii_case(HOST)),
        "{text:?}"
    );
    assert!(url.port().is_none() && url.username().is_empty() && url.password().is_none());
    let again = WebUrl::parse(link.as_str(), HOST).expect("an accepted link is accepted again");
    assert_eq!(again, link, "{text:?}");
});
