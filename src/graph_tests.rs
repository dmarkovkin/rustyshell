use super::*;

fn commit(hash: &str, parents: &[&str]) -> Commit {
    Commit {
        hash: hash.to_owned(),
        parents: parents.iter().map(|parent| (*parent).to_owned()).collect(),
        labels: Vec::new(),
        time: 0,
        author: String::new(),
        subject: String::new(),
    }
}

#[test]
fn a_straight_history_stays_in_one_lane() {
    let rows = layout(&[commit("c", &["b"]), commit("b", &["a"]), commit("a", &[])]);
    assert!(rows.iter().all(|row| row.lane == 0 && row.width == 1));
    assert_eq!(rows[0].segments, [Segment { upper: false, from: 0, to: 0 }]);
    assert_eq!(rows[1].segments, [Segment { upper: true, from: 0, to: 0 }, Segment { upper: false, from: 0, to: 0 }]);
    assert_eq!(rows[2].segments, [Segment { upper: true, from: 0, to: 0 }]);
}

#[test]
fn a_merge_opens_a_lane_that_joins_again() {
    // m merges b into a line that continues with a.
    let rows = layout(&[commit("m", &["a", "b"]), commit("b", &["a"]), commit("a", &[])]);
    assert_eq!((rows[0].lane, rows[1].lane, rows[2].lane), (0, 1, 0));
    assert!(rows[0].segments.contains(&Segment { upper: false, from: 0, to: 1 }));
    // Lane 0 passes beside b, and both lanes end in a.
    assert!(rows[1].segments.contains(&Segment { upper: false, from: 0, to: 0 }));
    assert!(rows[2].segments.contains(&Segment { upper: true, from: 1, to: 0 }));
    assert_eq!(rows[2].width, 2);
}

#[test]
fn separate_tips_get_separate_lanes() {
    let rows = layout(&[commit("x", &["a"]), commit("y", &["a"]), commit("a", &[])]);
    assert_eq!((rows[0].lane, rows[1].lane, rows[2].lane), (0, 1, 0));
    assert!(rows[2].segments.contains(&Segment { upper: true, from: 1, to: 0 }));
}

#[test]
fn reads_parents_labels_and_time() {
    let scope = Scope::default();
    let line = "abcdef0123\u{1f}p1 p2\u{1f}HEAD -> refs/heads/main, refs/remotes/origin/main, refs/remotes/origin/HEAD, refs/remotes/origin/wip, tag: refs/tags/v1\u{1f}1700000000\u{1f}Me\u{1f}Merge it\n";
    let commits = parse(line, scope);
    assert_eq!(commits.len(), 1);
    let found = &commits[0];
    assert_eq!(found.short_hash(), "abcdef01");
    assert_eq!(found.parents, ["p1", "p2"]);
    assert_eq!(found.time, 1_700_000_000);
    assert_eq!(
        found.labels,
        [
            Label::Branch { name: "main".into(), head: true, remotes: vec!["origin".into()] },
            Label::Remote("origin/wip".into()),
            Label::Tag("v1".into()),
        ]
    );
}

#[test]
fn remotes_can_be_hidden() {
    let line = "a\u{1f}\u{1f}refs/heads/main, refs/remotes/origin/main, refs/remotes/origin/wip\u{1f}0\u{1f}Me\u{1f}x\n";
    let commits = parse(line, Scope { all: true, remotes: false });
    assert_eq!(commits[0].labels, [Label::Branch { name: "main".into(), head: false, remotes: Vec::new() }]);
}

#[test]
fn a_branch_with_a_slash_stays_local() {
    let line = "a\u{1f}\u{1f}refs/heads/feature/x\u{1f}0\u{1f}Me\u{1f}x\n";
    let commits = parse(line, Scope::default());
    assert_eq!(commits[0].labels, [Label::Branch { name: "feature/x".into(), head: false, remotes: Vec::new() }]);
}

#[test]
fn the_scope_chooses_the_refs() {
    assert!(arguments(Scope { all: false, remotes: true }).ends_with(&["HEAD".to_owned()]));
    assert!(!arguments(Scope { all: false, remotes: true }).contains(&"--branches".to_owned()));
    assert!(arguments(Scope { all: true, remotes: true }).contains(&"--remotes".to_owned()));
    assert!(!arguments(Scope { all: true, remotes: false }).contains(&"--remotes".to_owned()));
}

#[test]
fn ages_are_short() {
    assert_eq!(age(30), "now");
    assert_eq!(age(300), "5m");
    assert_eq!(age(3 * 3_600 + 5), "3h");
    assert_eq!(age(4 * 86_400), "4d");
    assert_eq!(age(15 * 86_400), "2w");
    assert_eq!(age(70 * 86_400), "2mo");
    assert_eq!(age(800 * 86_400), "2y");
}
