//! ASPM's log, split by project. ASPM sends one log for all of them and doesn't say whose a message
//! is, so it is read from the text: ASPM names the project where work starts and ends.

use std::collections::VecDeque;

/// The bytes kept.
pub const MAX: usize = 200_000;

/// How messages begin that name their project.
const NAMING: [&str; 16] = [
    "> ",
    "[",
    "SUCCESS: ",
    "FAILED: ",
    "WAITING: ",
    "CONFLICT: ",
    "STOPPED: ",
    "STOP FAILED: ",
    "Pull of ",
    "Push of ",
    "Saved .claspignore: ",
    "Stashed ",
    "Applied stash ",
    "Dropped stash ",
    "Discarded local changes of ",
    "Aborted the merge of ",
];

struct Line {
    seq: u64,
    /// The name of its project; `None` shows it in every window.
    project: Option<String>,
    text: String,
}

#[derive(Default)]
pub struct Log {
    lines: VecDeque<Line>,
    bytes: usize,
    /// The number of the next line. A page that has seen fewer than `start` begins anew.
    next: u64,
    start: u64,
    /// Whose messages without a name are, and whose function ran last.
    current: Option<String>,
    running: Option<String>,
    /// Rows of an execution log: the message after them tells whose they are.
    rows: Vec<String>,
}

/// What a page is missing.
pub struct News {
    pub reset: bool,
    pub text: String,
    pub seen: u64,
}

/// `[2026-12-23 15:10:07] `, which starts every message of ASPM.
fn after_stamp(line: &str) -> Option<&str> {
    let (stamp, rest) = line.strip_prefix('[')?.split_at_checked(19)?;
    let date = stamp.bytes().enumerate().all(|(i, b)| match i {
        4 | 7 => b == b'-',
        10 => b == b' ',
        13 | 16 => b == b':',
        _ => b.is_ascii_digit(),
    });
    rest.strip_prefix("] ").filter(|_| date)
}

/// The longest of `names` that stands in `text` as whole words.
fn named<'a>(text: &str, names: &'a [String]) -> Option<&'a String> {
    let whole = |name: &str| {
        text.match_indices(name).any(|(at, _)| {
            let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
            !word(text[..at].chars().next_back()) && !word(text[at + name.len()..].chars().next())
        })
    };
    names
        .iter()
        .filter(|n| !n.is_empty() && whole(n))
        .max_by_key(|n| n.len())
}

impl Log {
    /// Whose `message` is; `None` when no known project is meant.
    fn owner(&mut self, message: &str, names: &[String]) -> Option<String> {
        let body = after_stamp(message).unwrap_or(message);
        let head = body.trim_start_matches('\n').lines().next().unwrap_or("");
        let starts_work = head.starts_with("> ") && !head.starts_with("> clasp");
        let project_line = head.contains(" project: ");
        if (project_line || NAMING.iter().any(|p| head.starts_with(p)))
            && let Some(name) = named(head, names)
        {
            // `Name > function()`: other work may go on meanwhile
            let run = head.contains(&format!("{name} > "));
            if run {
                self.running = Some(name.clone());
            }
            if !run || starts_work {
                self.current = Some(name.clone());
            }
            return Some(name.clone());
        }
        if starts_work {
            self.current = None;
        } else if project_line || head.starts_with("Opening in ") {
            return None;
        }
        self.current.clone()
    }

    fn push(&mut self, project: Option<String>, text: &str) {
        let text = format!("{}\n", text.trim_end_matches(['\r', '\n']));
        self.bytes += text.len();
        self.lines.push_back(Line {
            seq: self.next,
            project,
            text,
        });
        self.next += 1;
        while self.bytes > MAX
            && let Some(old) = self.lines.pop_front()
        {
            self.bytes -= old.text.len();
        }
    }

    /// A message of ASPM. Those about none of the projects `names` are left out.
    pub fn add(&mut self, message: &str, names: &[String]) {
        if after_stamp(message).is_some_and(|body| body.starts_with("    ")) {
            return self.rows.push(message.to_owned());
        }
        let owner = self.owner(message, names);
        for row in std::mem::take(&mut self.rows) {
            // A run's result set `running` just now
            if let Some(project) = self.running.clone() {
                self.push(Some(project), &row);
            }
        }
        if let Some(project) = owner {
            self.push(Some(project), message);
        }
    }

    /// A message of this plugin, for every window.
    pub fn note(&mut self, text: &str) {
        self.push(None, text);
    }

    /// Starts anew with the end of ASPM's log.
    pub fn replace(&mut self, text: &str, names: &[String]) {
        *self = Self {
            next: self.next + 1,
            start: self.next + 1,
            ..Self::default()
        };
        let mut message = String::new();
        for line in text.split_inclusive('\n') {
            if after_stamp(line).is_some() && !message.is_empty() {
                self.add(&std::mem::take(&mut message), names);
            }
            message.push_str(line);
        }
        if !message.is_empty() {
            self.add(&message, names);
        }
    }

    pub fn clear(&mut self, project: Option<&str>) {
        self.lines
            .retain(|l| l.project.is_some() && l.project.as_deref() != project);
        self.bytes = self.lines.iter().map(|l| l.text.len()).sum();
    }

    /// The lines of `project` from number `seen` on.
    pub fn since(&self, seen: u64, project: Option<&str>) -> News {
        let reset = seen < self.start || seen > self.next;
        let text = self
            .lines
            .iter()
            .filter(|l| reset || l.seq >= seen)
            .filter(|l| l.project.is_none() || l.project.as_deref() == project)
            .map(|l| l.text.as_str())
            .collect();
        News {
            reset,
            text,
            seen: self.next,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SNAPSHOT: &str = "tail of a cut message\n\
        [2026-12-23 14:00:00] ASPM started.\n\
        [2026-12-23 14:00:01] \n> Pushing My App...\n\
        [2026-12-23 14:00:02] Pushed 1 files.\n Other.js\n\
        [2026-12-23 14:00:03] SUCCESS: My App pushed.\n\
        [2026-12-23 14:00:04] \n> Running My App > edit() in Chrome...\n\
        [2026-12-23 14:00:05] \n> Pulling Other...\n\
        [2026-12-23 14:00:06]     14.00.05  Info  row\n\
        [2026-12-23 14:00:07] Fetching from Google...\n\
        [2026-12-23 14:00:08] SUCCESS: My App > edit() completed.\n\
        [2026-12-23 14:00:09] Kept: .git\n\
        [2026-12-23 14:00:10] Added project: New One (X)\n\
        [2026-12-23 14:00:11] \n> Pushing New One...\n\
        [2026-12-23 14:00:12] Checking Google for newer changes...\n";

    fn names() -> Vec<String> {
        ["App", "My App", "Other"].map(String::from).into()
    }

    fn times(log: &Log, project: &str) -> Vec<String> {
        let text = log.since(0, Some(project)).text;
        text.lines()
            .filter(|l| after_stamp(l).is_some())
            .map(|l| l[18..20].to_owned())
            .collect()
    }

    #[test]
    fn messages_go_to_the_project_they_are_about() {
        let mut log = Log::default();
        log.replace(SNAPSHOT, &names());
        assert_eq!(times(&log, "My App"), ["01", "02", "03", "04", "06", "08"]);
        assert_eq!(times(&log, "Other"), ["05", "07", "09"]);
        assert!(times(&log, "App").is_empty(), "part of another name");
        assert_eq!(log.since(0, None).text, "", "an unlisted folder");
        assert!(log.since(0, Some("My App")).text.contains("\n Other.js\n"));
    }

    #[test]
    fn a_page_gets_only_what_it_misses() {
        let mut log = Log::default();
        log.replace("[2026-12-23 14:00:01] > Pushing Other...\n", &names());
        // Two functions at once: the result after the rows tells whose they are
        for text in [
            "[2026-12-23 14:00:01] [My App > a()] Execution started",
            "[2026-12-23 14:00:01] [App > b()] Execution started",
            "[2026-12-23 14:00:01]     row",
            "[2026-12-23 14:00:01] SUCCESS: My App > a() completed.",
        ] {
            log.add(text, &names());
        }
        assert!(log.since(0, Some("My App")).text.contains("    row"));

        let first = log.since(0, Some("Other"));
        assert!(first.reset);
        log.add("[2026-12-23 14:00:02] Checking...", &names());
        log.note("own");
        let news = log.since(first.seen, Some("Other"));
        assert!(!news.reset);
        assert_eq!(news.text, "[2026-12-23 14:00:02] Checking...\nown\n");
        assert_eq!(log.since(first.seen, Some("My App")).text, "own\n");
        assert_eq!(log.since(news.seen, Some("Other")).text, "");
        log.clear(Some("My App"));
        assert!(!times(&log, "Other").is_empty(), "cleared for one project");
        log.replace("", &names());
        assert!(log.since(news.seen, Some("Other")).reset);
        log.add(&format!("> Pushing Other {}", "é".repeat(MAX)), &names());
        assert!(log.bytes <= MAX);
    }
}
