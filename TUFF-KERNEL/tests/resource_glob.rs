#![cfg(not(target_os = "uefi"))]

extern crate alloc;

#[path = "../src/storage/resource_glob.rs"]
mod resource_glob;

use resource_glob::{GlobError, GlobPattern};

fn matches(pattern: &str, candidate: &str) -> bool {
    GlobPattern::parse(pattern).unwrap().matches(candidate)
}

#[test]
fn matches_literal_and_single_component_wildcards() {
    assert!(matches("/secure/a.txt", "/secure/a.txt"));
    assert!(matches("/secure/*", "/secure/a.txt"));
    assert!(!matches("/secure/*", "/secure/sub/a.txt"));
    assert!(matches("/secure/?.txt", "/secure/a.txt"));
    assert!(!matches("/secure/?.txt", "/secure/ab.txt"));
}

#[test]
fn matches_character_classes_and_ranges() {
    assert!(matches("/secure/[abc].txt", "/secure/a.txt"));
    assert!(matches("/secure/[abc].txt", "/secure/b.txt"));
    assert!(matches("/secure/[abc].txt", "/secure/c.txt"));
    assert!(!matches("/secure/[abc].txt", "/secure/d.txt"));
    assert!(matches("/secure/[a-c].txt", "/secure/b.txt"));
}

#[test]
fn double_star_matches_zero_or_more_components() {
    assert!(matches("/project/**/result.*", "/project/result.txt"));
    assert!(matches("/project/**/result.*", "/project/a/b/result.bin"));
    assert!(matches("/**", "/"));
    assert!(matches("/**", "/a/b"));
}

#[test]
fn question_mark_matches_one_unicode_scalar() {
    assert!(matches("/secure/?.txt", "/secure/猫.txt"));
    assert!(!matches("/secure/?.txt", "/secure/猫犬.txt"));
}

#[test]
fn rejects_invalid_patterns() {
    assert_eq!(GlobPattern::parse(""), Err(GlobError::EmptyPattern));
    assert_eq!(
        GlobPattern::parse("/secure/[abc.txt"),
        Err(GlobError::UnterminatedClass)
    );
    assert_eq!(GlobPattern::parse("/secure/[]"), Err(GlobError::EmptyClass));
    assert_eq!(
        GlobPattern::parse("/secure/[z-a].txt"),
        Err(GlobError::InvalidRange)
    );
    assert_eq!(
        GlobPattern::parse("/secure/a**b"),
        Err(GlobError::InvalidDoubleStar)
    );
}
