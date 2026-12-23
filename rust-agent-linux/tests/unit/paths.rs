use rust_agent::domain::{safe_component, safe_file_name, safe_rel};

#[test]
fn safe_rel_accepts_plain_relative_paths() {
    assert!(safe_rel("train.py").is_ok());
    assert!(safe_rel("src/train.py").is_ok());
}

#[test]
fn safe_rel_rejects_escapes() {
    for bad in ["", "/etc/passwd", "../x", "a/../../x", "./x", "a/.."] {
        assert!(safe_rel(bad).is_err(), "{bad:?} aurait dû être refusé");
    }
}

#[test]
fn safe_component_rejects_separators_and_dots() {
    assert!(safe_component("job-1_a.b").is_ok());
    for bad in ["", ".", "..", "a/b", "a\\b", "a b", "é"] {
        assert!(
            safe_component(bad).is_err(),
            "{bad:?} aurait dû être refusé"
        );
    }
}

#[test]
fn safe_file_name_strips_directories() {
    assert_eq!(safe_file_name("a/b/c.py").unwrap(), "c.py");
    assert!(safe_file_name("..").is_err());
    assert!(safe_file_name("").is_err());
}
