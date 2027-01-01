//! Template materialize durability: unique temp paths, no-replace
//! publish, parent-dir fsync, and the AlreadyExists fallthrough.
use super::*;
use crate::kernel::store::template::{Published, is_fresh_target, materialize};

fn unique_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("oir_tpl_{name}_{}_{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn tmp_files(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(std::result::Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| {
            Path::new(n)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("tmp"))
        })
        .collect();
    out.sort();
    out
}

fn cleanup(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
}

fn assert_v2_store(store: &Store) {
    assert_eq!(user_version(store), 2);
    assert_eq!(pragma_i64(store, "application_id"), 18630);
    let tables = table_names(store);
    for name in [
        "sessions",
        "events",
        "blobs",
        "projects",
        "mcp_catalog",
        "counters",
        "jobs",
    ] {
        assert!(
            tables.iter().any(|t| t == name),
            "missing table {name}: {tables:?}"
        );
    }
}

#[test]
fn template_concurrent_store_open_is_safe() {
    let dir = unique_dir("concurrent_open");
    let path = dir.join("store.db");
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let path = path.clone();
                scope.spawn(move || {
                    let store = Store::open(&path).expect("concurrent open");
                    assert_v2_store(&store);
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
    });
    let store = Store::open(&path).unwrap();
    assert_v2_store(&store);
    drop(store);
    assert!(
        tmp_files(&dir).is_empty(),
        "leftover: {:?}",
        tmp_files(&dir)
    );
    let store = Store::open(&path).unwrap();
    assert_v2_store(&store);
    drop(store);
    assert!(
        tmp_files(&dir).is_empty(),
        "leftover: {:?}",
        tmp_files(&dir)
    );
    cleanup(&dir);
}

#[test]
fn template_concurrent_materialize_has_single_winner() {
    let dir = unique_dir("materialize_race");
    let path = dir.join("store.db");
    let outcomes: Vec<Published> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let path = path.clone();
                scope.spawn(move || materialize(&path).expect("materialize"))
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let created = outcomes
        .iter()
        .filter(|o| **o == Published::Created)
        .count();
    let exists = outcomes
        .iter()
        .filter(|o| **o == Published::AlreadyExists)
        .count();
    assert_eq!((created, exists), (1, 7), "outcomes: {outcomes:?}");
    assert!(!is_fresh_target(&path));
    assert!(
        tmp_files(&dir).is_empty(),
        "leftover: {:?}",
        tmp_files(&dir)
    );
    cleanup(&dir);
}

#[test]
fn template_existing_empty_file_opens_as_v2() {
    let dir = unique_dir("empty_target");
    let path = dir.join("store.db");
    std::fs::File::create(&path).unwrap();
    assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
    assert!(is_fresh_target(&path));
    let store = Store::open(&path).unwrap();
    assert_v2_store(&store);
    drop(store);
    assert!(std::fs::metadata(&path).unwrap().len() > 0);
    assert!(
        tmp_files(&dir).is_empty(),
        "leftover: {:?}",
        tmp_files(&dir)
    );
    cleanup(&dir);
}

#[test]
fn template_materialize_never_replaces_existing_target() {
    let dir = unique_dir("no_replace");
    let file = dir.join("store.db");
    std::fs::write(&file, b"keep these bytes").unwrap();
    assert_eq!(materialize(&file).unwrap(), Published::AlreadyExists);
    assert_eq!(std::fs::read(&file).unwrap(), b"keep these bytes");
    let empty = dir.join("empty.db");
    std::fs::write(&empty, b"").unwrap();
    assert_eq!(materialize(&empty).unwrap(), Published::AlreadyExists);
    assert_eq!(std::fs::metadata(&empty).unwrap().len(), 0);
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let real = dir.join("real.db");
        std::fs::write(&real, b"real bytes").unwrap();
        let link = dir.join("link.db");
        symlink(&real, &link).unwrap();
        assert_eq!(materialize(&link).unwrap(), Published::AlreadyExists);
        let link_meta = std::fs::symlink_metadata(&link).unwrap();
        assert!(link_meta.file_type().is_symlink(), "symlink replaced");
        assert_eq!(std::fs::read_link(&link).unwrap(), real);
        assert_eq!(std::fs::read(&real).unwrap(), b"real bytes");
    }
    assert!(
        tmp_files(&dir).is_empty(),
        "leftover: {:?}",
        tmp_files(&dir)
    );
    cleanup(&dir);
}

#[cfg(unix)]
#[test]
fn template_open_follows_symlink_and_dangling_symlink() {
    use std::os::unix::fs::symlink;
    let dir = unique_dir("symlink_open");
    let real = dir.join("real.db");
    {
        let store = Store::open(&real).unwrap();
        assert_v2_store(&store);
    }
    let link = dir.join("link.db");
    symlink(&real, &link).unwrap();
    let store = Store::open(&link).unwrap();
    assert_v2_store(&store);
    drop(store);
    let link_meta = std::fs::symlink_metadata(&link).unwrap();
    assert!(link_meta.file_type().is_symlink(), "symlink replaced");
    assert_eq!(std::fs::read_link(&link).unwrap(), real);
    // Dangling symlink: publish refuses to replace the link; the open
    // follows it and creates the target file as a fresh v2 store.
    let missing = dir.join("missing.db");
    let dangling = dir.join("dangling.db");
    symlink(&missing, &dangling).unwrap();
    assert_eq!(materialize(&dangling).unwrap(), Published::AlreadyExists);
    let store = Store::open(&dangling).unwrap();
    assert_v2_store(&store);
    drop(store);
    let dangling_meta = std::fs::symlink_metadata(&dangling).unwrap();
    assert!(dangling_meta.file_type().is_symlink(), "symlink replaced");
    assert!(std::fs::symlink_metadata(&missing).unwrap().is_file());
    assert!(
        tmp_files(&dir).is_empty(),
        "leftover: {:?}",
        tmp_files(&dir)
    );
    cleanup(&dir);
}

/// Success path of publish + parent-directory fsync. The fsync call itself
/// is not observable from the public surface (code inspection carries that
/// half); this checks the published image in a temp dir holds the only
/// entry, leaves no temp file, and opens as a v2 store.
#[test]
fn template_materialize_publishes_in_temp_dir() {
    let dir = unique_dir("publish");
    let path = dir.join("store.db");
    assert!(is_fresh_target(&path));
    assert_eq!(materialize(&path).unwrap(), Published::Created);
    assert!(!is_fresh_target(&path));
    let meta = std::fs::metadata(&path).unwrap();
    assert!(meta.is_file());
    assert!(meta.len() > 0);
    let entries: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(std::result::Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(entries, vec!["store.db".to_string()]);
    let store = Store::open(&path).unwrap();
    assert_v2_store(&store);
    drop(store);
    cleanup(&dir);
}
