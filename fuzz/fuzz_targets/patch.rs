//! A file's diff, as GitHub sends it: written by the pull request's author.
//! Parsing returns a patch or an error, never a panic. In a patch, each
//! hunk's lines are numbered on from its start on each side, as many as its
//! header says, and a comment anchors on the side the line is on. The
//! budget keeps a diff that fits exactly, using it up, and refuses one a
//! line or a byte over.
#![no_main]

use libfuzzer_sys::fuzz_target;
use revu_kernel::DiffSide;
use revu_pull_requests::domain::{FileDiff, Patch, PatchBudget};

fuzz_target!(|text: &str| {
    let parsed = Patch::parse(text);
    if let Ok(patch) = &parsed {
        for hunk in &patch.hunks {
            let old: Vec<u32> = hunk.lines.iter().filter_map(|l| l.old_line()).collect();
            let new: Vec<u32> = hunk.lines.iter().filter_map(|l| l.new_line()).collect();
            assert_eq!(old.len(), hunk.old_lines as usize, "{text:?}");
            assert_eq!(new.len(), hunk.new_lines as usize, "{text:?}");
            for (numbers, start) in [(&old, hunk.old_start), (&new, hunk.new_start)] {
                if let Some(&first) = numbers.first() {
                    assert_eq!(first, start, "{text:?}");
                }
                assert!(numbers.windows(2).all(|w| w[1] == w[0] + 1), "{text:?}");
            }
            for line in &hunk.lines {
                let anchor = line.anchor("src/lib.rs");
                let expected = match anchor.side {
                    DiffSide::Left => line.old_line().filter(|_| line.new_line().is_none()),
                    DiffSide::Right => line.new_line(),
                };
                assert_eq!(Some(anchor.line), expected, "{text:?}");
            }
        }
    }
    let _ = FileDiff::from_patch(Some(text), &mut PatchBudget::default());
    let (lines, bytes) = (text.lines().count(), text.len());
    let mut exact = PatchBudget::new(lines, bytes);
    match FileDiff::from_patch(Some(text), &mut exact) {
        FileDiff::Parsed(_) => {
            assert!(parsed.is_ok(), "{text:?}");
            assert_eq!((exact.lines_left(), exact.bytes_left()), (0, 0), "{text:?}");
        }
        FileDiff::Unreadable(_) => assert!(parsed.is_err(), "{text:?}"),
        other => panic!("an exact fit was refused: {other:?} for {text:?}"),
    }
    if lines > 0 {
        let short = FileDiff::from_patch(Some(text), &mut PatchBudget::new(lines - 1, bytes));
        assert_eq!(short, FileDiff::NotLoaded, "a line over for {text:?}");
    }
    if bytes > 0 {
        let short = FileDiff::from_patch(Some(text), &mut PatchBudget::new(lines, bytes - 1));
        assert_eq!(short, FileDiff::NotLoaded, "a byte over for {text:?}");
    }
});
