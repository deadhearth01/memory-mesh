//! `mm setup` makes MemoryMesh the agents' default memory by writing a managed block into
//! their global instruction files. It must keep the user's own content, never duplicate
//! the block, refresh it in place, and honour dry runs.

use memorymesh::setup::{has_memory_rules, write_memory_rules, MEMORY_RULES, RULES_END};

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("mm-setup-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d.join("CLAUDE.md")
}

#[test]
fn rules_are_added_once_and_keep_the_users_own_instructions() {
    let p = tmp("keep");
    std::fs::write(&p, "# My rules\n\nAlways use tabs.\n").unwrap();
    assert_eq!(
        write_memory_rules(&p, true).unwrap(),
        "would make MemoryMesh the default memory"
    );
    assert!(!has_memory_rules(&p), "dry run writes nothing");

    assert_eq!(
        write_memory_rules(&p, false).unwrap(),
        "MemoryMesh is now the default memory"
    );
    let s = std::fs::read_to_string(&p).unwrap();
    assert!(s.starts_with("# My rules\n\nAlways use tabs.\n"));
    assert!(s.contains(MEMORY_RULES) && s.contains("call `recall`"));
    assert_eq!(
        write_memory_rules(&p, false).unwrap(),
        "already the default memory"
    );
    assert_eq!(
        std::fs::read_to_string(&p)
            .unwrap()
            .matches(RULES_END)
            .count(),
        1,
        "idempotent"
    );
}

#[test]
fn an_outdated_block_is_refreshed_in_place() {
    let p = tmp("refresh");
    std::fs::write(
        &p,
        "before\n\n<!-- memorymesh:begin old version -->\nold text\n<!-- memorymesh:end -->\nafter\n",
    )
    .unwrap();
    write_memory_rules(&p, false).unwrap();
    let s = std::fs::read_to_string(&p).unwrap();
    assert!(s.starts_with("before\n\n<!-- memorymesh:begin"));
    assert!(s.ends_with("<!-- memorymesh:end -->\nafter\n"), "{s}");
    assert!(!s.contains("old text"));
}

#[test]
fn a_missing_file_and_folder_are_created() {
    let d = std::env::temp_dir().join(format!("mm-setup-{}-new/deep", std::process::id()));
    let p = d.join("GEMINI.md");
    let _ = std::fs::remove_dir_all(&d);
    write_memory_rules(&p, false).unwrap();
    assert!(has_memory_rules(&p));
}
