//! A file's diff, as GitHub sends it: written by the pull request's author.
//! Parsing returns a patch or an error, never a panic, and a patch's lines
//! answer for their line numbers and anchors.
#![no_main]

use libfuzzer_sys::fuzz_target;
use revu_pull_requests::domain::{FileDiff, Patch, PatchBudget};

fuzz_target!(|text: &str| {
    if let Ok(patch) = Patch::parse(text) {
        for hunk in &patch.hunks {
            for line in &hunk.lines {
                let _ = (line.old_line(), line.new_line(), line.anchor("src/lib.rs"));
            }
        }
    }
    // Through the budget, as the app reads a pull request: the full one,
    // and one the diff only just fits or just passes.
    let _ = FileDiff::from_patch(Some(text), &mut PatchBudget::default());
    let lines = text.lines().count();
    for (lines, bytes) in [(lines, text.len()), (lines.saturating_sub(1), text.len())] {
        let mut budget = PatchBudget::new(lines, bytes);
        if let FileDiff::Parsed(_) = FileDiff::from_patch(Some(text), &mut budget) {
            assert_eq!((budget.lines_left(), budget.bytes_left()), (0, 0));
        }
    }
});
