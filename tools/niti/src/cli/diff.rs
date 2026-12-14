//! A unified diff of two texts by their lines, with three lines of context.

/// The lines of unchanged text kept around each change.
const CONTEXT: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Equal,
    Delete,
    Insert,
}

/// The unified diff from `old` to `new`, headed `--- <old_name>` and
/// `+++ <new_name>`, or the empty string when they have the same lines.
pub fn unified(old_name: &str, old: &[&str], new_name: &str, new: &[&str]) -> String {
    let script = edit_script(old, new);
    let hunks = hunks(&script);
    if hunks.is_empty() {
        return String::new();
    }

    let mut diff = format!("--- {old_name}\n+++ {new_name}\n");
    for (start, end) in hunks {
        let (old_before, new_before) = consumed(&script[..start]);
        let (old_len, new_len) = consumed(&script[start..end]);
        diff.push_str(&format!(
            "@@ -{} +{} @@\n",
            range(old_before, old_len),
            range(new_before, new_len)
        ));
        let (mut old_index, mut new_index) = (old_before, new_before);
        for op in &script[start..end] {
            match op {
                Op::Equal => {
                    push_line(&mut diff, ' ', old[old_index]);
                    old_index += 1;
                    new_index += 1;
                }
                Op::Delete => {
                    push_line(&mut diff, '-', old[old_index]);
                    old_index += 1;
                }
                Op::Insert => {
                    push_line(&mut diff, '+', new[new_index]);
                    new_index += 1;
                }
            }
        }
    }
    diff
}

/// The shortest edit script from `old` to `new`, read off a table of the
/// longest common subsequences of their suffixes. Within a change, deletions
/// come before insertions.
fn edit_script(old: &[&str], new: &[&str]) -> Vec<Op> {
    let mut common = vec![vec![0usize; new.len() + 1]; old.len() + 1];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            common[i][j] = if old[i] == new[j] {
                common[i + 1][j + 1] + 1
            } else {
                common[i + 1][j].max(common[i][j + 1])
            };
        }
    }

    let mut script = Vec::with_capacity(old.len() + new.len());
    let (mut i, mut j) = (0, 0);
    while i < old.len() || j < new.len() {
        if i < old.len() && j < new.len() && old[i] == new[j] {
            script.push(Op::Equal);
            i += 1;
            j += 1;
        } else if j == new.len() || (i < old.len() && common[i + 1][j] >= common[i][j + 1]) {
            script.push(Op::Delete);
            i += 1;
        } else {
            script.push(Op::Insert);
            j += 1;
        }
    }
    script
}

/// The ranges of `script` each hunk covers: every change with up to
/// [`CONTEXT`] unchanged lines on either side, two changes in one hunk when
/// their context would meet.
fn hunks(script: &[Op]) -> Vec<(usize, usize)> {
    let mut hunks: Vec<(usize, usize)> = Vec::new();
    for (index, op) in script.iter().enumerate() {
        if *op == Op::Equal {
            continue;
        }
        let start = index.saturating_sub(CONTEXT);
        let end = (index + 1 + CONTEXT).min(script.len());
        match hunks.last_mut() {
            Some(last) if start <= last.1 => last.1 = end,
            _ => hunks.push((start, end)),
        }
    }
    hunks
}

/// How many lines of the old and of the new text `ops` covers.
fn consumed(ops: &[Op]) -> (usize, usize) {
    ops.iter().fold((0, 0), |(old, new), op| match op {
        Op::Equal => (old + 1, new + 1),
        Op::Delete => (old + 1, new),
        Op::Insert => (old, new + 1),
    })
}

/// `<start>,<len>` of a hunk's side, `start` counted from 1; a side of no
/// lines starts at the line it follows.
fn range(before: usize, len: usize) -> String {
    let start = if len == 0 { before } else { before + 1 };
    format!("{start},{len}")
}

fn push_line(diff: &mut String, sign: char, line: &str) {
    diff.push(sign);
    diff.push_str(line);
    diff.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<&str> {
        text.lines().collect()
    }

    #[test]
    fn same_lines_have_no_diff() {
        let text = lines("a\nb\nc");

        assert_eq!(unified("old", &text, "new", &text), "");
    }

    #[test]
    fn a_changed_line_is_removed_and_added_between_three_lines_of_context() {
        let old = lines("1\n2\n3\n4\n5\n6\n7\n8\n9");
        let new = lines("1\n2\n3\n4\nfive\n6\n7\n8\n9");

        assert_eq!(
            unified("old", &old, "new", &new),
            "--- old\n+++ new\n@@ -2,7 +2,7 @@\n 2\n 3\n 4\n-5\n+five\n 6\n 7\n 8\n"
        );
    }

    #[test]
    fn changes_far_apart_are_separate_hunks_and_near_ones_share_one() {
        let old = lines("a\n1\n2\n3\n4\n5\n6\n7\nb\n8\nc");
        let new = lines("A\n1\n2\n3\n4\n5\n6\n7\nB\n8\nC");

        assert_eq!(
            unified("old", &old, "new", &new),
            concat!(
                "--- old\n+++ new\n",
                "@@ -1,4 +1,4 @@\n-a\n+A\n 1\n 2\n 3\n",
                "@@ -6,6 +6,6 @@\n 5\n 6\n 7\n-b\n+B\n 8\n-c\n+C\n",
            )
        );
    }

    #[test]
    fn lines_only_added_or_only_removed_count_from_the_line_they_follow() {
        assert_eq!(
            unified("old", &lines("a\nb"), "new", &lines("a\nx\nb")),
            "--- old\n+++ new\n@@ -1,2 +1,3 @@\n a\n+x\n b\n"
        );
        assert_eq!(
            unified("old", &[], "new", &lines("x")),
            "--- old\n+++ new\n@@ -0,0 +1,1 @@\n+x\n"
        );
        assert_eq!(
            unified("old", &lines("x"), "new", &[]),
            "--- old\n+++ new\n@@ -1,1 +0,0 @@\n-x\n"
        );
    }
}
