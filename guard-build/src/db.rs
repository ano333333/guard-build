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

// A single local crate avoids recursively invoking Cargo from build.rs.
pub fn load(root: &Path, cfg: &ra_ap_cfg::CfgOptions) -> (RootDatabase, Vec<PathBuf>) {
    let root = root.canonicalize().expect("cannot find crate root");
    let dir = root.parent().unwrap();
    let mut paths = vec![];
    collect(dir, &mut paths);
    paths.sort();
    let mut change = ChangeWithProcMacros::default();
    let mut files = FileSet::default();
    let mut graph = CrateGraphBuilder::default();
    for (index, path) in paths.iter().enumerate() {
        let id = FileId::from_raw(index as u32);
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
    (db, paths)
}
