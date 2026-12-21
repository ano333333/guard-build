use ra_ap_base_db::*;
use ra_ap_hir::ChangeWithProcMacros;
use ra_ap_ide_db::RootDatabase;
use ra_ap_syntax::Edition;
use std::{
    fs,
    path::{Path, PathBuf},
};

fn collect(dir: &Path, paths: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if entry.file_type().unwrap().is_dir() {
            collect(&path, paths);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            paths.push(path);
        }
    }
}

/// The loaded source files and the [`FileId`] each was given in the database.
pub(crate) struct FileTable {
    /// Sorted. A file's id is its index.
    paths: Vec<PathBuf>,
}

impl FileTable {
    fn new(mut paths: Vec<PathBuf>) -> Self {
        paths.sort();
        Self { paths }
    }

    fn iter(&self) -> impl Iterator<Item = (FileId, &PathBuf)> {
        self.paths
            .iter()
            .enumerate()
            .map(|(index, path)| (FileId::from_raw(index as u32), path))
    }

    /// The path of a file loaded into the database.
    pub(crate) fn path(&self, id: FileId) -> &Path {
        &self.paths[id.index() as usize]
    }
}

// A single local crate avoids recursively invoking Cargo from build.rs.
pub fn load(root: &Path, cfg: &ra_ap_cfg::CfgOptions) -> (RootDatabase, FileTable) {
    let root = root.canonicalize().expect("cannot find crate root");
    let dir = root.parent().unwrap();
    let mut paths = vec![];
    collect(dir, &mut paths);
    let table = FileTable::new(paths);
    let mut change = ChangeWithProcMacros::default();
    let mut files = FileSet::default();
    let mut graph = CrateGraphBuilder::default();
    for (id, path) in table.iter() {
        files.insert(id, VfsPath::from(AbsPathBuf::assert_utf8(path.clone())));
        change.change_file(id, Some(fs::read_to_string(path).unwrap()));
        if path == &root {
            graph.add_crate_root(
                id,
                Edition::Edition2024,
                None,
                None,
                cfg.clone(),
                None,
                Default::default(),
                CrateOrigin::Local {
                    repo: None,
                    name: None,
                },
                vec![],
                TargetKind::Other,
                AbsPathBuf::assert_utf8(dir.to_owned()).into(),
                CrateWorkspaceData {
                    target: Err("local source analysis".into()),
                    toolchain: None,
                }
                .into(),
            );
        }
    }
    change.set_roots(vec![SourceRoot::new_local(files)]);
    change.set_crate_graph(graph);
    let mut db = RootDatabase::new(None);
    change.apply(&mut db);
    (db, table)
}
