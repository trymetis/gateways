use proptest::prelude::*;

use super::*;

#[test]
fn a_name_with_a_slash_is_refused() {
    assert_eq!(
        "plans/2026".parse::<EntryName>(),
        Err(EntryNameError::Character)
    );
}

#[test]
fn a_name_of_two_dots_is_refused() {
    assert_eq!("..".parse::<EntryName>(), Err(EntryNameError::Dots));
}

#[test]
fn a_name_with_three_dots_is_accepted() {
    assert!("...".parse::<EntryName>().is_ok());
}

#[test]
fn a_name_over_the_limit_is_refused() {
    assert_eq!(
        "n".repeat(MAX_ENTRY_NAME_BYTES + 1).parse::<EntryName>(),
        Err(EntryNameError::TooLong)
    );
}

#[test]
fn a_number_goes_before_a_files_extension_and_after_a_folders_name() {
    let numbered = |name: &str, kind| {
        let name: EntryName = name.parse().unwrap();
        name.numbered(kind, 2).to_string()
    };
    assert_eq!(
        [
            numbered("report.pdf", EntryKind::File),
            numbered("logs.tar.gz", EntryKind::File),
            numbered("notes", EntryKind::File),
            numbered(".env", EntryKind::File),
            numbered("v1.2", EntryKind::Folder),
        ],
        [
            "report (2).pdf",
            "logs.tar (2).gz",
            "notes (2)",
            ".env (2)",
            "v1.2 (2)"
        ]
    );
}

proptest! {
    #[test]
    fn a_numbered_name_is_a_name_of_its_own(name in "[^/\\p{Cc}]{1,255}", number in 1_u32..) {
        if let Ok(name) = name.parse::<EntryName>() {
            for kind in [EntryKind::File, EntryKind::Folder] {
                let numbered = name.numbered(kind, number);
                prop_assert_eq!(numbered.as_str().parse(), Ok(numbered.clone()));
                prop_assert_ne!(numbered, name.numbered(kind, number - 1));
            }
        }
    }
}
