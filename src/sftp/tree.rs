//! The file tree of a server, flattened into rows. Folders are read when they are opened.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::wire::Kind;
use super::{Listing, RemotePath};
use crate::preview::{Line, ListRow, MUTED_COLOR, PLAIN, RowMark, colored};

/// What a folder is known to hold.
enum Folder {
    Reading,
    Read(Vec<Node>, bool),
    Failed(String),
}

#[derive(Clone)]
struct Node {
    path: RemotePath,
    name: String,
    folder: bool,
    /// The size of a regular file; other things have nothing to show or to copy.
    size: Option<u64>,
}

/// What stands on a row: an entry, or words about a folder.
enum Row {
    Entry(Node),
    Words,
}

/// What a click asks for.
#[derive(Debug, PartialEq, Eq)]
pub enum Click {
    /// The folder's entries are not known yet.
    Read(RemotePath),
    Show { path: RemotePath, size: Option<u64> },
    Nothing,
}

pub struct RemoteTree {
    root: Option<RemotePath>,
    folders: BTreeMap<RemotePath, Folder>,
    expanded: BTreeSet<RemotePath>,
    chosen: Option<Node>,
    rows: Vec<Row>,
    list: Arc<Vec<ListRow>>,
}

fn nodes(folder: &RemotePath, listing: Listing) -> Vec<Node> {
    let mut nodes: Vec<Node> = listing
        .entries
        .into_iter()
        .map(|entry| Node {
            path: folder.join(&entry.name),
            name: String::from_utf8_lossy(&entry.name).into_owned(),
            folder: entry.attributes.kind() == Kind::Folder,
            size: (entry.attributes.kind() == Kind::File).then_some(entry.attributes.size),
        })
        .collect();
    nodes.sort_by_cached_key(|node| (!node.folder, node.name.to_lowercase()));
    nodes
}

impl Default for RemoteTree {
    fn default() -> Self {
        Self::new()
    }
}

impl RemoteTree {
    pub fn new() -> Self {
        Self { root: None, folders: BTreeMap::new(), expanded: BTreeSet::new(), chosen: None, rows: Vec::new(), list: Arc::default() }
    }

    pub fn root(&self) -> Option<&RemotePath> {
        self.root.as_ref()
    }

    /// Shows another folder, whose entries follow.
    pub fn show(&mut self, root: RemotePath) {
        if self.root.as_ref() != Some(&root) {
            self.chosen = None;
        }
        self.root = Some(root);
        self.render();
    }

    /// The folders on screen, which a refresh reads again.
    pub fn open_folders(&self) -> Vec<RemotePath> {
        let shown = self.rows.iter().filter_map(|row| match row {
            Row::Entry(node) if node.folder && self.expanded.contains(&node.path) => Some(node.path.clone()),
            _ => None,
        });
        self.root.clone().into_iter().chain(shown).collect()
    }

    /// Takes what a folder holds.
    pub fn listed(&mut self, folder: RemotePath, result: Result<Listing, String>) {
        let found = match result {
            Ok(listing) => {
                let cut = listing.cut;
                Folder::Read(nodes(&folder, listing), cut)
            }
            Err(error) => Folder::Failed(error),
        };
        // A chosen entry that is gone must not be copied.
        if let (Folder::Read(nodes, _), Some(chosen)) = (&found, &self.chosen)
            && chosen.path.parent().as_ref() == Some(&folder)
        {
            self.chosen = nodes.iter().find(|node| node.path == chosen.path).cloned();
        }
        self.folders.insert(folder, found);
        self.render();
    }

    pub fn click(&mut self, index: usize) -> Click {
        let Some(Row::Entry(node)) = self.rows.get(index) else { return Click::Nothing };
        let node = node.clone();
        self.chosen = Some(node.clone());
        let click = if !node.folder {
            Click::Show { path: node.path, size: node.size }
        } else if self.expanded.remove(&node.path) {
            Click::Nothing
        } else {
            self.expanded.insert(node.path.clone());
            match self.folders.get(&node.path) {
                Some(Folder::Read(..) | Folder::Reading) => Click::Nothing,
                _ => {
                    self.folders.insert(node.path.clone(), Folder::Reading);
                    Click::Read(node.path)
                }
            }
        };
        self.render();
        click
    }

    /// The chosen entry, if it can be copied: its path, and its size if it is a file.
    pub fn chosen(&self) -> Option<(&RemotePath, Option<u64>)> {
        self.chosen.as_ref().filter(|node| node.folder || node.size.is_some()).map(|node| (&node.path, node.size))
    }

    /// The folder new files go to: the chosen one, the one the chosen file is in, or the root.
    pub fn target(&self) -> Option<RemotePath> {
        match &self.chosen {
            Some(node) if node.folder => Some(node.path.clone()),
            Some(node) => node.path.parent(),
            None => self.root.clone(),
        }
    }

    pub fn list(&self) -> &Arc<Vec<ListRow>> {
        &self.list
    }

    fn render(&mut self) {
        let mut rows = Vec::new();
        let mut list = Vec::new();
        if let Some(root) = &self.root {
            self.collect(root, 0, &mut rows, &mut list);
        }
        self.rows = rows;
        self.list = Arc::new(list);
    }

    fn collect(&self, folder: &RemotePath, depth: usize, rows: &mut Vec<Row>, list: &mut Vec<ListRow>) {
        let say = |words: &str, rows: &mut Vec<Row>, list: &mut Vec<ListRow>| {
            rows.push(Row::Words);
            list.push(ListRow { depth, mark: RowMark::Blank, line: Line::plain(words, colored(MUTED_COLOR)), selected: false });
        };
        match self.folders.get(folder) {
            None | Some(Folder::Reading) => say("Reading…", rows, list),
            Some(Folder::Failed(error)) => say(&format!("Cannot be read: {error}"), rows, list),
            Some(Folder::Read(nodes, cut)) => {
                for node in nodes {
                    let open = node.folder && self.expanded.contains(&node.path);
                    let (mark, style) = if node.folder { (RowMark::Folder { open }, colored(crate::preview::FOLDER_COLOR)) } else { (RowMark::Blank, PLAIN) };
                    let selected = self.chosen.as_ref().is_some_and(|chosen| chosen.path == node.path);
                    list.push(ListRow { depth, mark, line: Line::plain(&node.name, style), selected });
                    rows.push(Row::Entry(node.clone()));
                    if open {
                        self.collect(&node.path, depth + 1, rows, list);
                    }
                }
                if *cut {
                    say("… and more. Open a deeper folder by its path.", rows, list);
                } else if nodes.is_empty() {
                    say("Empty", rows, list);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Entry;
    use super::super::wire::Attributes;
    use super::*;

    fn entry(name: &str, mode: u32, size: u64) -> Entry {
        Entry { name: name.into(), attributes: Attributes { size, mode: Some(mode) }, link: false }
    }

    fn names(tree: &RemoteTree) -> Vec<String> {
        tree.list().iter().map(|row| row.line.pieces.iter().map(|piece| piece.text.as_str()).collect()).collect()
    }

    fn tree() -> RemoteTree {
        let mut tree = RemoteTree::new();
        tree.show(RemotePath::new("/srv"));
        let entries = vec![entry("b.txt", 0o100_644, 3), entry("A.txt", 0o100_644, 1), entry("www", 0o040_755, 0), entry("pipe", 0o010_644, 0)];
        tree.listed(RemotePath::new("/srv"), Ok(Listing { entries, cut: false }));
        tree
    }

    #[test]
    fn folders_come_first_and_are_read_when_opened() {
        let mut tree = tree();
        assert_eq!(names(&tree), ["www", "A.txt", "b.txt", "pipe"]);
        let www = RemotePath::new("/srv/www");
        assert_eq!(tree.click(0), Click::Read(www.clone()));
        assert_eq!(names(&tree)[1], "Reading…");
        assert_eq!(tree.click(1), Click::Nothing, "words are no entry");
        tree.listed(www.clone(), Ok(Listing { entries: vec![entry("index.html", 0o100_644, 9)], cut: false }));
        assert_eq!(names(&tree), ["www", "index.html", "A.txt", "b.txt", "pipe"]);
        assert_eq!(tree.open_folders(), [RemotePath::new("/srv"), www.clone()]);
        assert_eq!(tree.click(0), Click::Nothing);
        assert_eq!(names(&tree), ["www", "A.txt", "b.txt", "pipe"]);
        assert_eq!(tree.click(0), Click::Nothing, "it is known already");
        assert_eq!(names(&tree)[1], "index.html");
    }

    #[test]
    fn new_files_go_where_the_choice_is() {
        let mut tree = tree();
        assert_eq!(tree.target(), Some(RemotePath::new("/srv")));
        assert_eq!(tree.click(1), Click::Show { path: RemotePath::new("/srv/A.txt"), size: Some(1) });
        assert_eq!(tree.target(), Some(RemotePath::new("/srv")));
        assert_eq!(tree.chosen(), Some((&RemotePath::new("/srv/A.txt"), Some(1))));
        tree.click(3);
        assert_eq!(tree.chosen(), None, "a pipe cannot be copied");
        tree.click(0);
        assert_eq!(tree.target(), Some(RemotePath::new("/srv/www")));
    }

    #[test]
    fn a_chosen_file_that_is_gone_is_no_longer_chosen() {
        let mut tree = tree();
        tree.click(1);
        tree.listed(RemotePath::new("/srv"), Ok(Listing::default()));
        assert_eq!(tree.chosen(), None);
        assert_eq!(names(&tree), ["Empty"]);
        tree.listed(RemotePath::new("/srv"), Err("permission denied".to_owned()));
        assert_eq!(names(&tree), ["Cannot be read: permission denied"]);
    }
}
