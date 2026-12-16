//! A file's diff, as GitHub sends it in the `patch` field of a changed file:
//! unified-diff hunks without the `---`/`+++` file headers.
//!
//! The text is written by the pull request's author, so the parser never
//! panics and never trusts the hunk headers: every count is checked against
//! the lines that follow, and line numbers use checked arithmetic.

use revu_kernel::{DiffSide, LineAnchor};

/// Most lines one patch may have, headers included; GitHub's web diff stops
/// at the same number. Each line costs a few dozen bytes beyond its text,
/// so this bounds memory per file. Bigger diffs are opened in the browser.
pub const MAX_PATCH_LINES: usize = 20_000;

/// A parsed diff of one file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Patch {
    pub hunks: Vec<Hunk>,
}

/// One `@@ -a,b +c,d @@` block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    pub old_start: u32,
    pub old_lines: u32,
    pub new_start: u32,
    pub new_lines: u32,
    /// The text after the second `@@`, usually the enclosing function.
    pub section: String,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Context,
    Added,
    Removed,
}

/// One line of a hunk, with its line numbers in the old and new file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: LineKind,
    /// Set for context and removed lines.
    pub old_line: Option<u32>,
    /// Set for context and added lines.
    pub new_line: Option<u32>,
    /// The line without its `+`, `-` or ` ` prefix.
    pub text: String,
    /// Followed by `\ No newline at end of file`.
    pub no_newline_at_end: bool,
}

impl DiffLine {
    /// Where a review comment on this line attaches: removed lines on the
    /// old side, everything else on the new side.
    pub fn anchor(&self, path: &str) -> LineAnchor {
        let (line, side) = match self.kind {
            LineKind::Removed => (self.old_line, DiffSide::Left),
            LineKind::Context | LineKind::Added => (self.new_line, DiffSide::Right),
        };
        LineAnchor {
            path: path.to_owned(),
            // Always set for these kinds; the parser guarantees it.
            line: line.unwrap_or_default(),
            side,
        }
    }
}

/// Why a patch could not be read. `line` counts from 1 in the patch text.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unreadable diff, line {line}: {problem}")]
pub struct PatchError {
    pub line: usize,
    pub problem: Problem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Problem {
    #[error("expected a hunk header (@@ -a,b +c,d @@)")]
    MissingHunkHeader,
    #[error("malformed hunk header")]
    BadHunkHeader,
    #[error("a line must start with ' ', '+', '-' or '\\'")]
    BadLinePrefix,
    #[error("more lines than the hunk header says")]
    HunkTooLong,
    #[error("fewer lines than the hunk header says")]
    HunkTooShort,
    #[error("'\\ No newline at end of file' must follow a line")]
    StrayNoNewlineMarker,
    #[error("line number out of range")]
    LineNumberOverflow,
    #[error("more than {MAX_PATCH_LINES} lines")]
    TooLarge,
}

impl Patch {
    pub fn parse(text: &str) -> Result<Self, PatchError> {
        let mut hunks: Vec<Hunk> = Vec::new();
        // Lines still expected in the current hunk, and the next numbers.
        let mut old_left = 0u32;
        let mut new_left = 0u32;
        // Wider than a line number, so the last valid line can still advance.
        let mut old_next = 0u64;
        let mut new_next = 0u64;

        for (index, raw) in text.lines().enumerate() {
            let line = index + 1;
            let fail = |problem| PatchError { line, problem };
            if line > MAX_PATCH_LINES {
                return Err(fail(Problem::TooLarge));
            }

            if raw.starts_with('\\') {
                let previous = hunks.last_mut().and_then(|h| h.lines.last_mut());
                match previous {
                    Some(previous) => previous.no_newline_at_end = true,
                    None => return Err(fail(Problem::StrayNoNewlineMarker)),
                }
                continue;
            }

            if old_left == 0 && new_left == 0 {
                if !raw.starts_with("@@") {
                    let problem = if hunks.is_empty() {
                        Problem::MissingHunkHeader
                    } else {
                        Problem::HunkTooLong
                    };
                    return Err(fail(problem));
                }
                let hunk = parse_header(raw).ok_or_else(|| fail(Problem::BadHunkHeader))?;
                (old_left, new_left) = (hunk.old_lines, hunk.new_lines);
                (old_next, new_next) = (hunk.old_start.into(), hunk.new_start.into());
                hunks.push(hunk);
                continue;
            }

            // Some tools strip the space from empty context lines.
            let (prefix, body) = match raw.chars().next() {
                Some(c) => (c, &raw[c.len_utf8()..]),
                None => (' ', ""),
            };
            let kind = match prefix {
                ' ' => LineKind::Context,
                '+' => LineKind::Added,
                '-' => LineKind::Removed,
                '@' => return Err(fail(Problem::HunkTooShort)),
                _ => return Err(fail(Problem::BadLinePrefix)),
            };
            let takes_old = kind != LineKind::Added;
            let takes_new = kind != LineKind::Removed;
            if (takes_old && old_left == 0) || (takes_new && new_left == 0) {
                return Err(fail(Problem::HunkTooLong));
            }

            let number =
                |next: u64| u32::try_from(next).map_err(|_| fail(Problem::LineNumberOverflow));
            let old_line = if takes_old {
                Some(number(old_next)?)
            } else {
                None
            };
            let new_line = if takes_new {
                Some(number(new_next)?)
            } else {
                None
            };
            if takes_old {
                old_left -= 1;
                old_next += 1;
            }
            if takes_new {
                new_left -= 1;
                new_next += 1;
            }

            // Counts are non-zero only after a header, so a hunk exists.
            let Some(hunk) = hunks.last_mut() else {
                return Err(fail(Problem::MissingHunkHeader));
            };
            hunk.lines.push(DiffLine {
                kind,
                old_line,
                new_line,
                text: body.to_owned(),
                no_newline_at_end: false,
            });
        }

        if old_left != 0 || new_left != 0 {
            return Err(PatchError {
                line: text.lines().count() + 1,
                problem: Problem::HunkTooShort,
            });
        }
        Ok(Self { hunks })
    }
}

/// `@@ -12,9 +12,21 @@ impl Limiter {`. A missing count means 1.
fn parse_header(raw: &str) -> Option<Hunk> {
    let rest = raw.strip_prefix("@@ -")?;
    let (ranges, section) = rest.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let (old_start, old_lines) = parse_range(old)?;
    let (new_start, new_lines) = parse_range(new)?;
    Some(Hunk {
        old_start,
        old_lines,
        new_start,
        new_lines,
        section: section.trim_start().to_owned(),
        lines: Vec::new(),
    })
}

fn parse_range(range: &str) -> Option<(u32, u32)> {
    let number = |s: &str| {
        // `u32::from_str` accepts a leading `+`; a range never has one.
        if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) {
            s.parse().ok()
        } else {
            None
        }
    };
    let (start, count) = match range.split_once(',') {
        Some((start, count)) => (number(start)?, number(count)?),
        None => (number(range)?, 1),
    };
    // Lines count from 1; git writes a start of 0 only for an empty range
    // (the old side of a new file, the new side of a deleted one).
    (start > 0 || count == 0).then_some((start, count))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
@@ -12,4 +12,5 @@ impl Limiter {
     pub fn check(&self) -> Decision {
-        let count = self.count();
+        let bucket = self.bucket();
+        bucket.refill();
         if over {
             return Refuse;
@@ -40,2 +41,2 @@ fn reset
-    self.counts.clear();
+    self.buckets.clear();
 }
";

    fn numbers(patch: &Patch) -> Vec<(LineKind, Option<u32>, Option<u32>)> {
        patch
            .hunks
            .iter()
            .flat_map(|h| &h.lines)
            .map(|l| (l.kind, l.old_line, l.new_line))
            .collect()
    }

    fn problem(text: &str) -> (usize, Problem) {
        let error = Patch::parse(text).unwrap_err();
        (error.line, error.problem)
    }

    #[test]
    fn numbers_old_and_new_lines() {
        use LineKind::*;
        let patch = Patch::parse(SAMPLE).unwrap();
        assert_eq!(patch.hunks.len(), 2);
        let first = &patch.hunks[0];
        assert_eq!(
            (
                first.old_start,
                first.old_lines,
                first.new_start,
                first.new_lines
            ),
            (12, 4, 12, 5)
        );
        assert_eq!(first.section, "impl Limiter {");
        assert_eq!(patch.hunks[1].section, "fn reset");
        assert_eq!(
            numbers(&patch),
            [
                (Context, Some(12), Some(12)),
                (Removed, Some(13), None),
                (Added, None, Some(13)),
                (Added, None, Some(14)),
                (Context, Some(14), Some(15)),
                (Context, Some(15), Some(16)),
                (Removed, Some(40), None),
                (Added, None, Some(41)),
                (Context, Some(41), Some(42)),
            ]
        );
        assert_eq!(first.lines[1].text, "        let count = self.count();");
    }

    #[test]
    fn anchors_follow_github_sides() {
        let patch = Patch::parse(SAMPLE).unwrap();
        let lines = &patch.hunks[0].lines;
        let anchor = |i: usize| lines[i].anchor("src/limits.rs");
        assert_eq!(
            anchor(1),
            LineAnchor {
                path: "src/limits.rs".into(),
                line: 13,
                side: DiffSide::Left
            }
        );
        assert_eq!(
            anchor(2),
            LineAnchor {
                path: "src/limits.rs".into(),
                line: 13,
                side: DiffSide::Right
            }
        );
        assert_eq!(anchor(0).side, DiffSide::Right);
        assert_eq!(anchor(0).line, 12);
    }

    #[test]
    fn new_and_deleted_files() {
        let added = Patch::parse("@@ -0,0 +1,2 @@\n+a\n+b").unwrap();
        assert_eq!(
            numbers(&added),
            [
                (LineKind::Added, None, Some(1)),
                (LineKind::Added, None, Some(2))
            ]
        );
        let deleted = Patch::parse("@@ -1,2 +0,0 @@\n-a\n-b\n").unwrap();
        assert_eq!(
            numbers(&deleted),
            [
                (LineKind::Removed, Some(1), None),
                (LineKind::Removed, Some(2), None)
            ]
        );
    }

    #[test]
    fn a_missing_count_means_one() {
        let patch = Patch::parse("@@ -3 +3 @@\n-old\n+new").unwrap();
        let hunk = &patch.hunks[0];
        assert_eq!(
            (hunk.old_lines, hunk.new_lines, hunk.section.as_str()),
            (1, 1, "")
        );
    }

    #[test]
    fn no_newline_markers_attach_to_the_line_before() {
        let patch = Patch::parse(
            "@@ -1 +1 @@\n-old\n\\ No newline at end of file\n+new\n\\ No newline at end of file",
        )
        .unwrap();
        let lines = &patch.hunks[0].lines;
        assert!(lines.iter().all(|l| l.no_newline_at_end));
        assert_eq!(lines.len(), 2);
    }

    #[test]
    fn empty_context_lines_and_crlf() {
        let patch = Patch::parse("@@ -1,3 +1,3 @@\r\n a\r\n\r\n-b\r\n+c\r\n").unwrap();
        let texts: Vec<_> = patch.hunks[0]
            .lines
            .iter()
            .map(|l| l.text.as_str())
            .collect();
        assert_eq!(texts, ["a", "", "b", "c"]);
    }

    #[test]
    fn keeps_unicode_and_hostile_text_as_is() {
        // Cleaning happens when drawing; the parser keeps the author's bytes.
        let patch = Patch::parse("@@ -1 +1 @@\n-café ✓\n+\u{202e}evil\x1b[2J").unwrap();
        assert_eq!(patch.hunks[0].lines[1].text, "\u{202e}evil\x1b[2J");
    }

    #[test]
    fn an_empty_patch_has_no_hunks() {
        assert_eq!(Patch::parse("").unwrap(), Patch::default());
    }

    #[test]
    fn rejects_malformed_patches() {
        use Problem::*;
        assert_eq!(problem("+a"), (1, MissingHunkHeader));
        assert_eq!(problem("diff --git a/x b/x"), (1, MissingHunkHeader));
        for header in [
            "@@ -1,2 +1,2",
            "@@ -a,2 +1,2 @@",
            "@@ -1,2 1,2 @@",
            "@@ -+1,2 +1,2 @@",
            "@@ -1,-2 +1,2 @@",
            "@@ - +1 @@",
            "@@ -1, +1 @@",
            "@@ -99999999999 +1 @@",
            "@@ -0,2 +0,2 @@",
            "@@ -0 +1 @@",
            "@@ -1 +0,1 @@",
        ] {
            assert_eq!(problem(header), (1, BadHunkHeader), "{header:?}");
        }
        assert_eq!(problem("@@ -1,2 +1,2 @@\n a\n*b"), (3, BadLinePrefix));
        assert_eq!(problem("@@ -1 +1 @@\n a\n b"), (3, HunkTooLong));
        assert_eq!(problem("@@ -1,0 +1 @@\n-a"), (2, HunkTooLong));
        assert_eq!(problem("@@ -1,3 +1,3 @@\n a\n"), (3, HunkTooShort));
        assert_eq!(
            problem("@@ -1,3 +1,3 @@\n a\n@@ -9 +9 @@\n a"),
            (3, HunkTooShort)
        );
        assert_eq!(
            problem("\\ No newline at end of file"),
            (1, StrayNoNewlineMarker)
        );
        assert_eq!(
            problem("@@ -4294967295,2 +1,2 @@\n a\n b"),
            (3, LineNumberOverflow)
        );
    }

    #[test]
    fn a_huge_count_with_few_lines_is_refused_without_allocating() {
        assert_eq!(
            problem("@@ -1,4000000000 +1,4000000000 @@\n a").1,
            Problem::HunkTooShort
        );
    }

    #[test]
    fn patches_over_the_line_limit_are_refused() {
        let patch = |lines: usize| {
            let mut text = format!("@@ -1,{lines} +1,{lines} @@\n");
            text.push_str(&" x\n".repeat(lines));
            text
        };
        assert!(Patch::parse(&patch(MAX_PATCH_LINES - 1)).is_ok());
        assert_eq!(
            problem(&patch(MAX_PATCH_LINES)),
            (MAX_PATCH_LINES + 1, Problem::TooLarge)
        );
    }

    #[test]
    fn never_panics_on_truncated_or_mutated_input() {
        let replacements = ['@', '+', '-', ' ', '\\', ',', '9', '\n', 'x', '\u{202e}'];
        for end in 0..=SAMPLE.len() {
            if !SAMPLE.is_char_boundary(end) {
                continue;
            }
            let _ = Patch::parse(&SAMPLE[..end]);
            for c in replacements {
                let mut mutated = String::from(&SAMPLE[..end]);
                mutated.push(c);
                mutated.push_str(SAMPLE.get(end + 1..).unwrap_or(""));
                let _ = Patch::parse(&mutated);
            }
        }
    }
}
