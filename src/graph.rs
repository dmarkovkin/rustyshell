//! A repository's history as a graph: commits with their branch labels, laid out in lanes.

const LENGTH: &str = "200";
const FORMAT: &str = "--format=%H%x1f%P%x1f%D%x1f%ct%x1f%an%x1f%s";
const SHORT_HASH: usize = 8;

/// Which commits the graph shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scope {
    /// Every branch and tag, or only what leads to the checked-out commit.
    pub all: bool,
    pub remotes: bool,
}

impl Default for Scope {
    fn default() -> Self {
        Self { all: true, remotes: true }
    }
}

/// The `git log` arguments for a scope, after the shared safety options.
pub fn arguments(scope: Scope) -> Vec<String> {
    let mut query = vec!["log", "--date-order", "--decorate=full", "-n", LENGTH, FORMAT];
    if scope.all {
        query.extend(["--branches", "--tags"]);
        if scope.remotes {
            query.push("--remotes");
        }
    }
    query.push("HEAD");
    query.into_iter().map(str::to_owned).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Label {
    /// A local branch, with the remotes that hold the same name.
    Branch { name: String, head: bool, remotes: Vec<String> },
    Remote(String),
    Tag(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub hash: String,
    pub parents: Vec<String>,
    pub labels: Vec<Label>,
    /// Seconds since 1970.
    pub time: i64,
    pub author: String,
    pub subject: String,
}

impl Commit {
    pub fn short_hash(&self) -> &str {
        &self.hash[..self.hash.len().min(SHORT_HASH)]
    }
}

/// Turns `%D` with full names into labels. A remote that matches a local branch joins its label.
fn labels(decoration: &str, remotes_shown: bool) -> Vec<Label> {
    let mut head = None;
    let (mut branches, mut remotes, mut tags) = (Vec::new(), Vec::new(), Vec::new());
    for item in decoration.split(", ").filter(|item| !item.is_empty()) {
        let item = match item.strip_prefix("HEAD -> ") {
            Some(rest) => {
                head = Some(rest);
                rest
            }
            None => item,
        };
        if let Some(name) = item.strip_prefix("refs/heads/") {
            branches.push(name);
        } else if let Some(name) = item.strip_prefix("tag: refs/tags/") {
            tags.push(Label::Tag(name.to_owned()));
        } else if let Some(name) = item.strip_prefix("refs/remotes/")
            && !name.ends_with("/HEAD")
        {
            remotes.push(name);
        }
    }
    let mut result: Vec<Label> = branches
        .iter()
        .map(|name| {
            let matching = |remote: &str| remote.split_once('/').is_some_and(|(_, branch)| branch == *name);
            let same = remotes.iter().filter(|remote| matching(remote)).map(|remote| remote.split('/').next().unwrap_or_default().to_owned()).collect();
            remotes.retain(|remote| !matching(remote));
            let head = head == Some(format!("refs/heads/{name}").as_str());
            Label::Branch { name: (*name).to_owned(), head, remotes: if remotes_shown { same } else { Vec::new() } }
        })
        .collect();
    if remotes_shown {
        result.extend(remotes.into_iter().map(|name| Label::Remote(name.to_owned())));
    }
    result.extend(tags);
    result
}

/// Reads the output of [`arguments`].
pub fn parse(output: &str, scope: Scope) -> Vec<Commit> {
    output
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('\u{1f}');
            let hash = fields.next()?.to_owned();
            let parents = fields.next()?.split_whitespace().map(str::to_owned).collect();
            let labels = labels(fields.next()?, scope.remotes);
            let time = fields.next()?.parse().ok()?;
            let author = fields.next()?.to_owned();
            let subject = fields.next().unwrap_or_default().to_owned();
            Some(Commit { hash, parents, labels, time, author, subject })
        })
        .collect()
}

/// Commits with their lanes, ready to draw.
#[derive(Debug)]
pub struct Graph {
    pub commits: Vec<Commit>,
    pub rows: Vec<Row>,
    /// When it was read, for the ages.
    pub read_at: i64,
}

impl Graph {
    pub fn new(commits: Vec<Commit>) -> Self {
        let rows = layout(&commits);
        let read_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs() as i64);
        Self { commits, rows, read_at }
    }
}

/// A line in one half of a row, from one lane to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    /// The upper half ends at the commit's height, the lower half starts there.
    pub upper: bool,
    pub from: usize,
    pub to: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub lane: usize,
    /// How many lanes the row needs.
    pub width: usize,
    pub segments: Vec<Segment>,
}

/// Places each commit in a lane. Lanes carry the commit they wait for; a commit takes the lane
/// that waits for it, and its first parent continues there.
pub fn layout(commits: &[Commit]) -> Vec<Row> {
    let mut lanes: Vec<Option<String>> = Vec::new();
    commits
        .iter()
        .map(|commit| {
            let waiting: Vec<usize> = (0..lanes.len()).filter(|&lane| lanes[lane].as_deref() == Some(commit.hash.as_str())).collect();
            let lane = match waiting.first() {
                Some(&lane) => lane,
                None => free_lane(&mut lanes),
            };
            let mut segments = Vec::new();
            for (index, slot) in lanes.iter().enumerate() {
                match slot {
                    Some(hash) if *hash == commit.hash => segments.push(Segment { upper: true, from: index, to: lane }),
                    Some(_) => {
                        segments.push(Segment { upper: true, from: index, to: index });
                        segments.push(Segment { upper: false, from: index, to: index });
                    }
                    None => {}
                }
            }
            for &merged in &waiting {
                lanes[merged] = None;
            }
            let mut parents = commit.parents.iter();
            if let Some(first) = parents.next() {
                lanes[lane] = Some(first.clone());
                segments.push(Segment { upper: false, from: lane, to: lane });
            }
            for parent in parents {
                let target = match lanes.iter().position(|slot| slot.as_deref() == Some(parent.as_str())) {
                    Some(existing) => existing,
                    None => {
                        let free = free_lane(&mut lanes);
                        lanes[free] = Some(parent.clone());
                        free
                    }
                };
                segments.push(Segment { upper: false, from: lane, to: target });
            }
            while lanes.last().is_some_and(Option::is_none) {
                lanes.pop();
            }
            let width = segments.iter().map(|segment| segment.from.max(segment.to) + 1).max().unwrap_or(1).max(lane + 1);
            Row { lane, width, segments }
        })
        .collect()
}

fn free_lane(lanes: &mut Vec<Option<String>>) -> usize {
    lanes.iter().position(Option::is_none).unwrap_or_else(|| {
        lanes.push(None);
        lanes.len() - 1
    })
}

/// How long ago, in the largest whole unit: `now`, `5m`, `3h`, `4d`, `2w`, `5mo`, `1y`.
pub fn age(seconds: i64) -> String {
    const UNITS: [(i64, &str); 6] =
        [(365 * 86_400, "y"), (30 * 86_400, "mo"), (7 * 86_400, "w"), (86_400, "d"), (3_600, "h"), (60, "m")];
    UNITS
        .iter()
        .find(|(length, _)| seconds >= *length)
        .map_or_else(|| "now".to_owned(), |(length, unit)| format!("{}{unit}", seconds / length))
}

#[cfg(test)]
#[path = "graph_tests.rs"]
mod tests;
