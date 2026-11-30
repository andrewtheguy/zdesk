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
/// The lines both share at the start and the end are set aside first, so the
/// quadratic table covers only what lies between them, a handful of lines for any
/// edit the screens make; past [`MAX_CELLS`] of it, the lines between are shown
/// as all removed and then all added rather than the table being built. Lines inside `[passwords]` and `[master]` are compared as written, so
/// a password changed under the same name is still a changed line, and shown
/// with their values hidden: what is in them is ciphertext, and nothing to read.
pub(super) fn diff(old: &str, new: &str) -> Vec<Line> {
    let old: Vec<_> = sections(old);
    let new: Vec<_> = sections(new);
    let head = old.iter().zip(&new).take_while(|(a, b)| a.0 == b.0).count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(|(a, b)| a.0 == b.0)
        .count();
    let mut lines: Vec<_> = new[..head]
        .iter()
        .map(|line| shown(Change::Same, *line))
        .collect();
    lines.extend(between(
        &old[head..old.len() - tail],
        &new[head..new.len() - tail],
    ));
    lines.extend(
        new[new.len() - tail..]
            .iter()
            .map(|line| shown(Change::Same, *line)),
    );
    lines
}

/// The most cells the table in [`between`] is built with: a few megabytes.
const MAX_CELLS: usize = 1 << 20;

/// `old` against `new` as their longest shared run of lines.
fn between(old: &[(&str, bool, bool)], new: &[(&str, bool, bool)]) -> Vec<Line> {
    let (n, m) = (old.len(), new.len());
    if (n + 1).saturating_mul(m + 1) > MAX_CELLS {
        return old
            .iter()
            .map(|line| shown(Change::Removed, *line))
            .chain(new.iter().map(|line| shown(Change::Added, *line)))
            .collect();
    }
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

/// Each line with whether its value is hidden: a line inside `[passwords]` or
/// `[master]`, however the header is quoted or escaped, or one that sets either
/// before any table, as a dotted key or an inline table; and whether it is
/// inside a multi-line string an earlier line opened, hidden whole if so.
fn sections(text: &str) -> Vec<(&str, bool, bool)> {
    // The first key of a path as TOML reads it, escapes and all; one that does
    // not parse is compared as written.
    let vault = |path: &str| {
        let parsed = toml_edit::Key::parse(path.trim()).ok();
        let name = match parsed.as_ref().and_then(|keys| keys.first()) {
            Some(key) => key.get(),
            None => path.split('.').next().unwrap_or("").trim(),
        };
        let name = name.trim_matches(['"', '\'']);
        matches!(name, "passwords" | "master")
    };
    let mut table: Option<bool> = None;
    // The quotes closing the multi-line string open at this line, and whether
    // its value is hidden.
    let mut open: Option<(&str, bool)> = None;
    text.lines()
        .map(|line| {
            if let Some((quotes, hidden)) = open {
                if line.matches(quotes).count() % 2 == 1 {
                    open = None;
                }
                return (line, hidden, true);
            }
            let trimmed = line.trim();
            if trimmed.starts_with('[') {
                let name = trimmed.trim_start_matches('[');
                let name = name.split(']').next().unwrap_or("");
                table = Some(vault(name));
            }
            let hidden = match table {
                Some(hidden) => hidden,
                None => trimmed.split_once('=').is_some_and(|(key, _)| vault(key)),
            };
            if !trimmed.starts_with('#') {
                open = ["\"\"\"", "'''"]
                    .into_iter()
                    .find(|quotes| line.matches(quotes).count() % 2 == 1)
                    .map(|quotes| (quotes, hidden));
            }
            (line, hidden, false)
        })
        .collect()
}

fn shown(change: Change, (line, hidden, inside): (&str, bool, bool)) -> Line {
    let text = match line.split_once('=') {
        _ if hidden && inside => "…".to_owned(),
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

    /// A vault written with a quoted or escaped header, a dotted key, an inline
    /// table or a multi-line string is hidden just the same.
    #[test]
    fn every_spelling_of_the_vault_is_hidden() {
        for (old, new) in [
            (
                "[\"passwords\"]\na = \"$ZD;old\"\n",
                "[\"passwords\"]\na = \"$ZD;new\"\n",
            ),
            (
                "[\"pass\\u0077ords\"]\na = \"$ZD;old\"\n",
                "[\"pass\\u0077ords\"]\na = \"$ZD;new\"\n",
            ),
            ("passwords.a = \"$ZD;old\"\n", "passwords.a = \"$ZD;new\"\n"),
            (
                "[passwords]\na = \"\"\"\n$ZD;old\n\"\"\"\n",
                "[passwords]\na = \"\"\"\n$ZD;new\n\"\"\"\n",
            ),
            (
                "passwords.a = '''\n$ZD;old'''\n",
                "passwords.a = '''\n$ZD;new'''\n",
            ),
            (
                "passwords = { a = \"$ZD;old\" }\n",
                "passwords = { a = \"$ZD;new\" }\n",
            ),
            (
                "master = { salt = \"s1\" }\n",
                "master = { salt = \"s2\" }\n",
            ),
        ] {
            let lines = diff(old, new);
            assert_eq!(
                lines
                    .iter()
                    .filter(|line| line.change != Change::Same)
                    .count(),
                2,
                "{old}"
            );
            assert!(
                lines
                    .iter()
                    .all(|line| !line.text.contains("$ZD") && !line.text.contains("s1")),
                "{lines:?}"
            );
        }
    }

    /// Past the bound, what lies between the shared lines is removed and added
    /// whole, and the shared lines around it are kept.
    #[test]
    fn a_change_too_large_to_compare_line_by_line_is_shown_whole() {
        let old: String = (0..1100).map(|i| format!("a{i}\n")).collect();
        let new: String = (0..1100).map(|i| format!("b{i}\n")).collect();
        let (old, new) = (format!("top\n{old}end\n"), format!("top\n{new}end\n"));
        let lines = diff(&old, &new);
        assert_eq!(lines.first().unwrap().change, Change::Same);
        assert_eq!(lines.last().unwrap().change, Change::Same);
        assert_eq!(lines[1].text, "a0");
        assert_eq!(lines[1101].text, "b0");
        assert_eq!(lines.len(), 2 + 2200);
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
