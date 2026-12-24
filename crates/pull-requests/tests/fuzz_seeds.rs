//! The fuzz targets start from the diffs in `fuzz/seeds/patch/`. A seed
//! that doesn't parse only teaches the fuzzer the parser's first error, so
//! every one must parse.

use std::fs;
use std::path::Path;

use revu_pull_requests::domain::Patch;

#[test]
fn every_patch_seed_parses() {
    let seeds = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/seeds/patch");
    let mut count = 0;
    for entry in fs::read_dir(&seeds).expect("fuzz/seeds/patch exists") {
        let path = entry.unwrap().path();
        let text = fs::read_to_string(&path).unwrap();
        let patch = Patch::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(!patch.hunks.is_empty(), "{}", path.display());
        count += 1;
    }
    assert!(count > 0, "no seeds in {}", seeds.display());
}
