//! The file tree of a workspace, flattened into rows.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use alacritty_terminal::vte::ansi::Rgb;

use super::{Line, MUTED_COLOR, PLAIN, colored};

/// Keeps a huge folder from stalling the window.
const MAX_ENTRIES_PER_FOLDER: usize = 2000;
const FOLDER_COLOR: Rgb = Rgb { r: 0x61, g: 0xaf, b: 0xef };
const SELECTED_BACKGROUND: Rgb = Rgb { r: 0x2f, g: 0x46, b: 0x59 };

#[derive(Clone)]
struct Row {
    path: PathBuf,
    name: String,
    depth: usize,
    is_directory: bool,
}

pub struct FileTree {
    root: PathBuf,
    expanded: BTreeSet<PathBuf>,
    selected: Option<PathBuf>,
    /// The folder clicked last, which outshines the selected file until a file is clicked.
    folder: Option<PathBuf>,
    rows: Vec<Row>,
    lines: Arc<Vec<Line>>,
    /// Grows whenever the rows are read or the open folders change, so a reading made away
    /// from the window is told from one that was overtaken.
    version: u64,
}

/// What a reading of the tree's folders needs, to run away from the window: a large project
/// with many folders open takes a while to list.
pub struct Scan {
    root: PathBuf,
    expanded: BTreeSet<PathBuf>,
    version: u64,
}

/// The rows a [`Scan`] found.
#[derive(Clone)]
pub struct Scanned {
    rows: Vec<Row>,
    version: u64,
}

impl std::fmt::Debug for Scanned {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Scanned({} rows)", self.rows.len())
    }
}

impl Scan {
    pub fn run(self) -> Scanned {
        let mut rows = Vec::new();
        collect(&self.expanded, &self.root, 0, &mut rows);
        Scanned { rows, version: self.version }
    }
}

/// The rows of `folder` and of the open folders in it.
fn collect(expanded: &BTreeSet<PathBuf>, folder: &Path, depth: usize, rows: &mut Vec<Row>) {
    for row in read_folder(folder, depth) {
        let path = row.path.clone();
        let open = row.is_directory && expanded.contains(&path);
        rows.push(row);
        if open {
            collect(expanded, &path, depth + 1, rows);
        }
    }
}

/// Symlinks are never entered, which keeps the tree finite and inside the workspace.
fn read_folder(path: &Path, depth: usize) -> Vec<Row> {
    let Ok(entries) = fs::read_dir(path) else { return Vec::new() };
    let mut rows: Vec<Row> = entries
        .flatten()
        .take(MAX_ENTRIES_PER_FOLDER)
        .map(|entry| Row {
            name: entry.file_name().to_string_lossy().into_owned(),
            is_directory: entry.file_type().is_ok_and(|kind| kind.is_dir()),
            path: entry.path(),
            depth,
        })
        .collect();
    rows.sort_by_cached_key(|row| (!row.is_directory, row.name.to_lowercase()));
    rows
}

impl FileTree {
    pub fn new(root: PathBuf) -> Self {
        let mut tree = Self {
            root,
            expanded: BTreeSet::new(),
            selected: None,
            folder: None,
            rows: Vec::new(),
            lines: Arc::default(),
            version: 0,
        };
        tree.refresh();
        tree
    }

    /// A reading of the folders as they are open now, for another thread to make.
    pub fn scan(&self) -> Scan {
        Scan { root: self.root.clone(), expanded: self.expanded.clone(), version: self.version }
    }

    /// Takes the rows a reading found. False when the tree changed since it was asked for, and
    /// the rows no longer fit.
    pub fn apply(&mut self, scanned: Scanned) -> bool {
        if scanned.version != self.version {
            return false;
        }
        self.rows = scanned.rows;
        self.render();
        true
    }

    fn render(&mut self) {
        let lines = self.rows.iter().map(|row| {
            let mut line = Line::default();
            line.push("  ".repeat(row.depth), PLAIN);
            if row.is_directory {
                let marker = if self.expanded.contains(&row.path) { "▾ " } else { "▸ " };
                line.push(marker, colored(MUTED_COLOR));
                line.push(row.name.as_str(), colored(FOLDER_COLOR));
            } else {
                line.push("  ", PLAIN);
                line.push(row.name.as_str(), PLAIN);
            }
            if self.folder.as_ref().or(self.selected.as_ref()) == Some(&row.path) {
                line.background = Some(SELECTED_BACKGROUND);
            }
            line
        });
        self.lines = Arc::new(lines.collect());
    }

    /// Reads the folders again.
    pub fn refresh(&mut self) {
        let mut rows = Vec::new();
        collect(&self.expanded, &self.root, 0, &mut rows);
        self.rows = rows;
        self.version += 1;
        self.render();
    }

    /// Opens or closes a folder and chooses it, or selects a file and returns its path.
    pub fn click(&mut self, index: usize) -> Option<PathBuf> {
        let row = self.rows.get(index)?;
        let path = row.path.clone();
        if row.is_directory {
            self.folder = Some(path.clone());
            if !self.expanded.remove(&path) {
                self.expanded.insert(path);
            }
            self.refresh();
            return None;
        }
        self.folder = None;
        self.selected = Some(path.clone());
        self.render();
        Some(path)
    }

    /// Opens the folders down to `path` and selects it. False when it lies outside the tree.
    pub fn reveal(&mut self, path: &Path) -> bool {
        let Ok(inside) = path.strip_prefix(&self.root) else { return false };
        let mut folder = self.root.clone();
        for part in inside.parent().into_iter().flat_map(Path::components) {
            folder.push(part);
            self.expanded.insert(folder.clone());
        }
        self.selected = Some(path.to_path_buf());
        self.folder = None;
        self.refresh();
        true
    }

    pub fn lines(&self) -> &Arc<Vec<Line>> {
        &self.lines
    }

    pub fn selected(&self) -> Option<&Path> {
        self.selected.as_deref()
    }

    /// The folder clicked after the last file, if one was.
    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    fn project() -> PathBuf {
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("rusty-tree-{}-{unique}", std::process::id()));
        fs::create_dir_all(root.join("src")).expect("folder");
        fs::write(root.join("src/main.rs"), "").expect("file");
        fs::write(root.join("Zebra.txt"), "").expect("file");
        fs::write(root.join("apple.txt"), "").expect("file");
        root
    }

    fn names(tree: &FileTree) -> Vec<&str> {
        tree.rows.iter().map(|row| row.name.as_str()).collect()
    }

    #[test]
    fn folders_come_first_then_names_ignoring_case() {
        assert_eq!(names(&FileTree::new(project())), ["src", "apple.txt", "Zebra.txt"]);
    }

    #[test]
    fn clicking_a_folder_opens_and_closes_it() {
        let mut tree = FileTree::new(project());
        assert_eq!(tree.click(0), None);
        assert_eq!(names(&tree), ["src", "main.rs", "apple.txt", "Zebra.txt"]);
        assert_eq!(tree.click(0), None);
        assert_eq!(names(&tree), ["src", "apple.txt", "Zebra.txt"]);
    }

    #[test]
    fn clicking_a_file_selects_it() {
        let mut tree = FileTree::new(project());
        let path = tree.click(1).expect("path");
        assert!(path.ends_with("apple.txt"));
        assert_eq!(tree.selected(), Some(path.as_path()));
        assert!(tree.lines()[1].background.is_some());
    }

    #[test]
    fn a_row_past_the_end_does_nothing() {
        assert_eq!(FileTree::new(project()).click(99), None);
    }

    #[test]
    fn a_reading_made_elsewhere_shows_unless_the_tree_changed_meanwhile() {
        let root = project();
        let mut tree = FileTree::new(root.clone());
        let scan = tree.scan();
        fs::write(root.join("new.txt"), "").expect("file");
        assert!(tree.apply(scan.run()));
        assert!(names(&tree).contains(&"new.txt"));
        // A folder opened after the reading was asked for is not in it.
        let overtaken = tree.scan();
        assert_eq!(tree.click(0), None);
        assert!(!tree.apply(overtaken.run()));
        assert!(names(&tree).contains(&"main.rs"));
    }

    #[test]
    fn refresh_finds_new_files() {
        let root = project();
        let mut tree = FileTree::new(root.clone());
        fs::write(root.join("new.txt"), "").expect("file");
        tree.refresh();
        assert!(names(&tree).contains(&"new.txt"));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_a_parent_folder_is_not_entered() {
        let root = project();
        std::os::unix::fs::symlink(&root, root.join("loop")).expect("link");
        let mut tree = FileTree::new(root);
        let index = names(&tree).iter().position(|name| *name == "loop").expect("row");
        assert!(tree.click(index).is_some());
        assert_eq!(names(&tree).len(), 4);
    }
}
