//! Unified diff of two texts, line by line. Its time and memory are bounded:
//! past [`MAX_EDITS`] changed lines, what differs is given as removed then
//! added.

use std::fmt::Write;

/// Lines of context around a change.
const CONTEXT: usize = 3;
/// Changed lines beyond which the shortest script is no longer looked for.
const MAX_EDITS: usize = 1000;

pub(crate) struct Diff {
    pub added: u32,
    pub removed: u32,
    pub text: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Op {
    Same,
    Removed,
    Added,
}

pub(crate) fn unified(old: &str, new: &str) -> Diff {
    let old: Vec<&str> = old.split_inclusive('\n').collect();
    let new: Vec<&str> = new.split_inclusive('\n').collect();
    let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (a, b) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);
    let middle = shortest(a, b).unwrap_or_else(|| {
        let mut ops = vec![Op::Removed; a.len()];
        ops.resize(a.len() + b.len(), Op::Added);
        ops
    });
    let mut ops = vec![Op::Same; head];
    ops.extend(middle);
    ops.resize(ops.len() + tail, Op::Same);
    render(&old, &new, &ops)
}

/// Myers: `None` past [`MAX_EDITS`].
fn shortest(a: &[&str], b: &[&str]) -> Option<Vec<Op>> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    let max = MAX_EDITS.min(a.len() + b.len()) as isize;
    // `v[k + max + 1]`: how far in `a` the best path of diagonal `k` goes.
    let mut v = vec![0isize; 2 * max as usize + 3];
    // For each number of edits, `v` on the diagonals it could use.
    let mut trace: Vec<Vec<isize>> = Vec::new();
    let at = |k: isize| (k + max + 1) as usize;
    let down = |k: isize, d: isize, left: isize, right: isize| k == -d || (k != d && left < right);
    for d in 0..=max {
        trace.push(v[at(-d - 1)..=at(d + 1)].to_vec());
        for k in (-d..=d).step_by(2) {
            let mut x = if down(k, d, v[at(k - 1)], v[at(k + 1)]) {
                v[at(k + 1)]
            } else {
                v[at(k - 1)] + 1
            };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                (x, y) = (x + 1, y + 1);
            }
            v[at(k)] = x;
            if x >= n && y >= m {
                return Some(walk_back(&trace, n, m));
            }
        }
    }
    None
}

fn walk_back(trace: &[Vec<isize>], n: isize, m: isize) -> Vec<Op> {
    let (mut x, mut y) = (n, m);
    let mut ops = Vec::new();
    for (d, v) in trace.iter().enumerate().rev() {
        let d = d as isize;
        let at = |k: isize| v[(k + d + 1) as usize];
        let k = x - y;
        let down = k == -d || (k != d && at(k - 1) < at(k + 1));
        let previous = if down { k + 1 } else { k - 1 };
        let (from_x, from_y) = if d == 0 {
            (0, 0)
        } else {
            (at(previous), at(previous) - previous)
        };
        while x > from_x && y > from_y {
            ops.push(Op::Same);
            (x, y) = (x - 1, y - 1);
        }
        if d > 0 {
            ops.push(if down { Op::Added } else { Op::Removed });
            (x, y) = (from_x, from_y);
        }
    }
    ops.reverse();
    ops
}

fn render(old: &[&str], new: &[&str], ops: &[Op]) -> Diff {
    let count = |op| u32::try_from(ops.iter().filter(|o| **o == op).count()).unwrap_or(u32::MAX);
    let (added, removed) = (count(Op::Added), count(Op::Removed));
    let mut text = String::new();
    // Lines of each side before the op `from`.
    let (mut from, mut i, mut j) = (0, 0, 0);
    while let Some(change) = ops[from..].iter().position(|o| *o != Op::Same) {
        let change = from + change;
        let start = change.saturating_sub(CONTEXT).max(from);
        // The hunk goes on while the next change is within twice the context.
        let mut last = change;
        for (at, op) in ops.iter().enumerate().skip(change + 1) {
            if *op != Op::Same {
                if at - last > 2 * CONTEXT + 1 {
                    break;
                }
                last = at;
            }
        }
        let end = (last + CONTEXT + 1).min(ops.len());
        (i, j) = (i + start - from, j + start - from);
        let lines = &ops[start..end];
        let of_old = lines.iter().filter(|o| **o != Op::Added).count();
        let of_new = lines.iter().filter(|o| **o != Op::Removed).count();
        let first = |before: usize, count: usize| before + usize::from(count > 0);
        let _ = writeln!(
            text,
            "@@ -{},{of_old} +{},{of_new} @@",
            first(i, of_old),
            first(j, of_new)
        );
        for op in lines {
            let (sign, line) = match op {
                Op::Same => (' ', old[i]),
                Op::Removed => ('-', old[i]),
                Op::Added => ('+', new[j]),
            };
            i += usize::from(*op != Op::Added);
            j += usize::from(*op != Op::Removed);
            text.push(sign);
            text.push_str(line.strip_suffix('\n').unwrap_or(line));
            text.push('\n');
        }
        from = end;
    }
    Diff {
        added,
        removed,
        text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both texts, read back from the signs of a diff with all their lines.
    fn sides(diff: &str) -> (String, String) {
        let (mut old, mut new) = (String::new(), String::new());
        for line in diff.lines().filter(|l| !l.starts_with("@@")) {
            let (sign, text) = line.split_at(1);
            if sign != "+" {
                old = old + text + "\n";
            }
            if sign != "-" {
                new = new + text + "\n";
            }
        }
        (old, new)
    }

    #[test]
    fn says_what_changed_with_its_context() {
        let diff = unified(
            "1\n2\n3\n4\n5\n6\n7\n8\n9\n",
            "1\n2\n3\n4\nfive\n6\n7\n8\n9\n",
        );
        assert_eq!((diff.added, diff.removed), (1, 1));
        assert_eq!(
            diff.text,
            "@@ -2,7 +2,7 @@\n 2\n 3\n 4\n-5\n+five\n 6\n 7\n 8\n"
        );
    }

    #[test]
    fn creation_deletion_and_far_changes() {
        assert_eq!(unified("", "a\nb\n").text, "@@ -0,0 +1,2 @@\n+a\n+b\n");
        assert_eq!(unified("a\n", "").text, "@@ -1,1 +0,0 @@\n-a\n");
        let lines: String = (0..40).map(|i| format!("{i}\n")).collect();
        let other = lines.replacen("2\n", "x\n", 1).replace("30\n", "y\n");
        let diff = unified(&lines, &other);
        assert_eq!(diff.text.matches("@@ ").count(), 2);
        assert_eq!((diff.added, diff.removed), (2, 2));
    }

    #[test]
    fn every_small_pair_reads_back() {
        let texts: Vec<String> = (0..81)
            .map(|mut n| {
                let mut text = String::new();
                for _ in 0..4 {
                    text += ["", "a\n", "b\n"][n % 3];
                    n /= 3;
                }
                text
            })
            .collect();
        for old in &texts {
            for new in &texts {
                let diff = unified(old, new);
                if old != new {
                    assert_eq!(sides(&diff.text), (old.clone(), new.clone()));
                }
            }
        }
    }

    #[test]
    fn a_rewrite_past_the_bound_is_quick() {
        let old: String = (0..60_000).map(|i| format!("a{i}\n")).collect();
        let new: String = (0..60_000).map(|i| format!("b{i}\n")).collect();
        let started = std::time::Instant::now();
        let diff = unified(&old, &new);
        assert_eq!((diff.added, diff.removed), (60_000, 60_000));
        assert!(started.elapsed().as_secs() < 20);
    }
}
