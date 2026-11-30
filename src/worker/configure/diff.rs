//! The lines a save changes, for the review screen to show before they are
//! written.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Change {
    Same,
    Added,
    Removed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Line {
    pub change: Change,
    pub text: String,
}

/// `old` against `new`, line by line, as the longest run of lines the two share.
///
/// A config is a few hundred lines at most, so the plain quadratic table is
/// enough. Lines inside `[passwords]` and `[master]` are compared as written, so
/// a password changed under the same name is still a changed line, and shown
/// with their values hidden: what is in them is ciphertext, and nothing to read.
pub(super) fn diff(old: &str, new: &str) -> Vec<Line> {
    let old: Vec<_> = sections(old);
    let new: Vec<_> = sections(new);
    let (n, m) = (old.len(), new.len());
    let mut table = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            table[i][j] = if old[i].0 == new[j].0 {
                table[i + 1][j + 1] + 1
            } else {
                table[i + 1][j].max(table[i][j + 1])
            };
        }
    }
    let mut lines = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if i < n && j < m && old[i].0 == new[j].0 {
            lines.push(shown(Change::Same, new[j]));
            i += 1;
            j += 1;
        } else if i < n && (j == m || table[i + 1][j] >= table[i][j + 1]) {
            // A line replaced reads as the old one going, then the new one.
            lines.push(shown(Change::Removed, old[i]));
            i += 1;
        } else {
            lines.push(shown(Change::Added, new[j]));
            j += 1;
        }
    }
    lines
}

/// The changed lines with `context` unchanged lines around each run of them;
/// `None` stands for the unchanged lines left out between two runs.
pub(super) fn hunks(lines: &[Line], context: usize) -> Vec<Option<&Line>> {
    let changed: Vec<_> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.change != Change::Same)
        .map(|(index, _)| index)
        .collect();
    let near = |index: usize| {
        changed
            .iter()
            .any(|&at| index + context >= at && index <= at + context)
    };
    let mut shown = Vec::new();
    let mut gap = false;
    for (index, line) in lines.iter().enumerate() {
        if near(index) {
            if gap && !shown.is_empty() {
                shown.push(None);
            }
            gap = false;
            shown.push(Some(line));
        } else {
            gap = true;
        }
    }
    shown
}

/// Each line with whether it is inside a table whose values are hidden.
fn sections(text: &str) -> Vec<(&str, bool)> {
    let mut hidden = false;
    text.lines()
        .map(|line| {
            let trimmed = line.trim();
            if trimmed.starts_with('[') {
                let name = trimmed.trim_start_matches('[');
                let name = name.split(']').next().unwrap_or("").trim();
                hidden = matches!(name, "passwords" | "master");
            }
            (line, hidden)
        })
        .collect()
}

fn shown(change: Change, (line, hidden): (&str, bool)) -> Line {
    let text = match line.split_once('=') {
        Some((key, _)) if hidden && !line.trim_start().starts_with('#') => {
            format!("{}= \"…\"", key)
        }
        _ => line.to_owned(),
    };
    Line { change, text }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_diff_shows_what_changed_and_hides_the_vault() {
        let old =
            "# mine\n[[targets]]\nname = \"a\"\nhost = \"x\"\n\n[passwords]\na = \"$ZD;old\"\n";
        let new =
            "# mine\n[[targets]]\nname = \"a\"\nhost = \"y\"\n\n[passwords]\na = \"$ZD;new\"\n";
        let lines = diff(old, new);
        let changed: Vec<_> = lines
            .iter()
            .filter(|line| line.change != Change::Same)
            .map(|line| (line.change, line.text.as_str()))
            .collect();
        assert_eq!(
            changed,
            [
                (Change::Removed, "host = \"x\""),
                (Change::Added, "host = \"y\""),
                (Change::Removed, "a = \"…\""),
                (Change::Added, "a = \"…\""),
            ]
        );
        assert!(lines.iter().all(|line| !line.text.contains("$ZD")));
    }

    #[test]
    fn hunks_keep_context_and_mark_what_is_left_out() {
        let old = "1\n2\n3\n4\n5\n6\n7\n8\n";
        let new = "1\nx\n3\n4\n5\n6\n7\ny\n";
        let lines = diff(old, new);
        let shown: Vec<_> = hunks(&lines, 1)
            .into_iter()
            .map(|line| line.map_or("…", |line| line.text.as_str()))
            .collect();
        assert_eq!(shown, ["1", "2", "x", "3", "…", "7", "8", "y"]);
    }
}
