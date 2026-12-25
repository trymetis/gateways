use proc_macro2::Span;
use quote::{ToTokens, quote};
use syn::{FieldValue, ItemStruct, LitStr, parse_quote};

use super::{Dialect, File, Folder, blocks, declared, expand, filled, migration, statements};

const NOTES: &str = "\
-- name: list
SELECT id FROM notes
    WHERE account = ?1

-- name: add
INSERT INTO notes (id) VALUES (?1)
";

const TABLES: &str = "-- component: Mail\nCREATE TABLE notes (id TEXT)\n";

fn files(files: &[(&str, &str)]) -> Vec<File> {
    files
        .iter()
        .map(|&(name, text)| File {
            name: name.to_owned(),
            text: text.to_owned(),
        })
        .collect()
}

fn folder(name: &str, components: &[(&str, &str)], migrations: &[(&str, &str)]) -> Folder {
    Folder::parse(format!("sql/{name}"), files(components), files(migrations)).unwrap()
}

fn refusal<T>(result: syn::Result<T>) -> String {
    result.err().unwrap().to_string()
}

#[test]
fn each_marker_names_the_sql_below_it() {
    let read: Vec<(String, String)> = statements("notes.sql", NOTES)
        .unwrap()
        .into_iter()
        .map(|statement| (statement.name.to_string(), statement.sql))
        .collect();

    assert_eq!(
        read,
        [
            (
                "list".to_owned(),
                "SELECT id FROM notes\n    WHERE account = ?1".to_owned()
            ),
            (
                "add".to_owned(),
                "INSERT INTO notes (id) VALUES (?1)".to_owned()
            ),
        ]
    );
}

#[test]
fn a_file_with_windows_line_endings_reads_the_same() {
    let read = statements("notes.sql", &NOTES.replace('\n', "\r\n")).unwrap();

    assert_eq!(read[0].name, "list");
    assert_eq!(read[0].sql, "SELECT id FROM notes\n    WHERE account = ?1");
}

#[test]
fn two_dashes_inside_a_line_are_part_of_the_sql() {
    let read = blocks("notes.sql", "-- name: list\nSELECT '--'\n  -- kept\n").unwrap();

    assert_eq!(read.len(), 1);
    assert_eq!(read[0].sql, "SELECT '--'\n  -- kept");
}

#[test]
fn sql_above_the_first_marker_is_refused() {
    assert_eq!(
        refusal(statements("notes.sql", "SELECT 1\n-- name: list\nSELECT 2")),
        "notes.sql holds SQL above its first marker"
    );
}

#[test]
fn a_marker_without_sql_is_refused() {
    assert_eq!(
        refusal(statements(
            "notes.sql",
            "-- name: list\n\n-- name: add\nSELECT 2"
        )),
        "notes.sql holds no SQL under `-- name: list`"
    );
}

#[test]
fn a_name_used_twice_is_refused() {
    assert_eq!(
        refusal(statements(
            "notes.sql",
            "-- name: list\nSELECT 1\n-- name: list\nSELECT 2"
        )),
        "notes.sql names `list` twice"
    );
}

#[test]
fn a_marker_of_another_kind_is_refused_among_statements() {
    assert_eq!(
        refusal(statements("notes.sql", "-- nmae: list\nSELECT 1")),
        "notes.sql holds `-- nmae: list`, where a statement starts with `-- name: …`"
    );
}

#[test]
fn a_statement_named_by_a_keyword_is_refused() {
    assert_eq!(
        refusal(statements("notes.sql", "-- name: move\nSELECT 1")),
        "notes.sql uses `move`, which is not a Rust name"
    );
}

#[test]
fn a_file_without_statements_is_refused() {
    assert_eq!(
        refusal(statements("notes.sql", "\n")),
        "notes.sql holds no statement"
    );
}

#[test]
fn a_lone_marker_separates_a_migrations_statements_and_a_semicolon_does_not() {
    let read = migration(
        "0000_notes.sql",
        "-- component: Mail
CREATE TABLE notes (id TEXT)
--
CREATE TRIGGER notes_added AFTER INSERT ON notes BEGIN
    DELETE FROM drafts;
    DELETE FROM copies;
END
",
    )
    .unwrap();

    assert_eq!(read.component, "Mail");
    assert_eq!(
        read.statements,
        [
            "CREATE TABLE notes (id TEXT)",
            "CREATE TRIGGER notes_added AFTER INSERT ON notes BEGIN
    DELETE FROM drafts;
    DELETE FROM copies;
END",
        ]
    );
}

#[test]
fn a_migration_without_a_component_is_refused() {
    let refused =
        "0000_notes.sql does not start with `-- component: …`, which every migration names";

    assert_eq!(
        refusal(migration(
            "0000_notes.sql",
            "--\nCREATE TABLE notes (id TEXT)"
        )),
        refused
    );
    assert_eq!(refusal(migration("0000_notes.sql", "")), refused);
}

#[test]
fn a_named_marker_inside_a_migration_is_refused() {
    assert_eq!(
        refusal(migration(
            "0000_notes.sql",
            "-- component: Mail\nSELECT 1\n-- component: Drive\nSELECT 2"
        )),
        "0000_notes.sql holds `-- component: Drive`, where a lone `--` separates statements"
    );
}

#[test]
fn migrations_numbered_from_zero_without_a_gap_are_in_order() {
    let numbered = folder(
        "sqlite",
        &[],
        &[("0001_notes_2", TABLES), ("0000_accounts", TABLES)],
    );

    assert!(numbered.check_order().is_ok());
}

#[test]
fn a_migration_out_of_order_is_refused() {
    let cases = [
        (
            ["0000_accounts", "0002_notes"],
            "the migration `0002_notes` is not `0001_`",
        ),
        (
            ["0000_accounts", "0000_notes"],
            "the migration `0000_notes` is not `0001_`",
        ),
        (
            ["0001_accounts", "0002_notes"],
            "the migration `0001_accounts` is not `0000_`",
        ),
        (
            ["00000_accounts", "0001_notes"],
            "the migration `00000_accounts` is not `0000_`",
        ),
    ];

    for ([first, second], refused) in cases {
        let numbered = folder("sqlite", &[], &[(first, TABLES), (second, TABLES)]);
        let message = refusal(numbered.check_order());
        assert!(message.starts_with(refused), "{message}");
    }
}

#[test]
fn a_migration_name_outside_lowercase_letters_digits_and_underscores_is_refused() {
    for id in ["0000_Notes", "0000_mail-search", "0000_"] {
        let named = folder("sqlite", &[], &[(id, TABLES)]);
        assert_eq!(
            refusal(named.check_order()),
            format!(
                "the migration `{id}` is not `0000_` and a name in lowercase letters, digits and underscores"
            )
        );
    }
}

#[test]
fn a_later_folder_replaces_the_files_it_shares_and_keeps_the_rest() {
    let under = folder(
        "sqlite",
        &[("notes", NOTES)],
        &[
            ("0000_notes", TABLES),
            ("0001_notes_search", "-- component: Mail\nCREATE fts5"),
        ],
    );
    let over = folder(
        "turso",
        &[],
        &[("0001_notes_search", "-- component: Mail\nCREATE fts")],
    );

    let overlaid = under.overlaid(over);

    assert_eq!(overlaid.components["notes"].len(), 2);
    assert_eq!(overlaid.migrations.len(), 2);
    assert_eq!(
        overlaid.migrations["0000_notes"].statements,
        ["CREATE TABLE notes (id TEXT)"]
    );
    assert_eq!(
        overlaid.migrations["0001_notes_search"].statements,
        ["CREATE fts"]
    );
}

fn holder() -> ItemStruct {
    parse_quote! {
        #[derive(Debug)]
        pub struct Statements {
            pub search: Render,
        }
    }
}

#[test]
fn a_statement_only_one_dialect_has_is_refused_whichever_it_is() {
    let list = "-- name: list\nSELECT id FROM notes";
    let refused = "sql/postgres/notes.sql has no `add`, which sql/sqlite/notes.sql has";
    let dialects = || {
        [
            folder("sqlite", &[("notes", NOTES)], &[]),
            folder("postgres", &[("notes", list)], &[]),
        ]
    };
    let mut reversed = dialects();
    reversed.reverse();

    assert_eq!(refusal(declared(&dialects(), holder())), refused);
    assert_eq!(refusal(declared(&reversed, holder())), refused);
}

#[test]
fn a_file_only_one_dialect_has_is_refused() {
    let sqlite = folder("sqlite", &[("notes", NOTES), ("tags", NOTES)], &[]);
    let postgres = folder("postgres", &[("notes", NOTES)], &[]);

    assert_eq!(
        refusal(declared(&[sqlite, postgres], holder())),
        "sql/postgres has no tags.sql, which sql/sqlite has"
    );
}

#[test]
fn a_migration_only_one_dialect_has_is_refused() {
    let sqlite = folder("sqlite", &[], &[]);
    let postgres = folder("postgres", &[], &[("0000_notes", TABLES)]);

    assert_eq!(
        refusal(declared(&[sqlite, postgres], holder())),
        "sql/sqlite/migrations has no 0000_notes.sql, which sql/postgres/migrations has"
    );
}

#[test]
fn dialects_may_order_their_statements_differently() {
    let reversed = "-- name: add\nINSERT\n-- name: list\nSELECT";
    let sqlite = folder("sqlite", &[("notes", NOTES)], &[]);
    let postgres = folder("postgres", &[("notes", reversed)], &[]);

    assert!(declared(&[sqlite, postgres], holder()).is_ok());
}

#[test]
fn each_file_becomes_a_struct_and_a_field_of_the_holder() {
    let sqlite = folder(
        "sqlite",
        &[("notes", NOTES), ("note_tags", "-- name: all\nSELECT 1")],
        &[("0000_notes", TABLES)],
    );

    assert_eq!(
        declared(&[sqlite], holder()).unwrap().to_string(),
        quote! {
            #[derive(Debug, Clone, Copy)]
            pub struct NoteTagsStatements {
                pub all: &'static str
            }
            #[derive(Debug, Clone, Copy)]
            pub struct NotesStatements {
                pub list: &'static str,
                pub add: &'static str
            }
            #[derive(Debug)]
            pub struct Statements {
                pub search: Render,
                pub note_tags: NoteTagsStatements,
                pub notes: NotesStatements,
                pub migrations: &'static [Migration]
            }
        }
        .to_string()
    );
}

#[test]
fn a_struct_without_named_fields_is_refused() {
    let sqlite = folder("sqlite", &[("notes", NOTES)], &[]);

    assert_eq!(
        refusal(declared(
            &[sqlite],
            parse_quote!(
                struct Statements;
            )
        )),
        "`statement_fields` applies only to structs with named fields"
    );
}

#[test]
fn a_dialect_is_filled_with_its_sql_its_migrations_and_the_given_fields() {
    let sqlite = folder(
        "sqlite",
        &[("notes", "-- name: list\nSELECT id FROM notes")],
        &[(
            "0000_notes",
            "-- component: Mail\nCREATE TABLE notes (id TEXT)\n--\nCREATE INDEX notes_id ON notes (id)",
        )],
    );
    let search: FieldValue = parse_quote!(search: search::render);

    assert_eq!(
        filled(&sqlite, &[search]).unwrap().to_string(),
        quote! {
            crate::statements::Statements {
                notes: crate::statements::NotesStatements { list: "SELECT id FROM notes" },
                migrations: &[crate::statements::Migration {
                    id: "0000_notes",
                    component: crate::migrate::Component::Mail,
                    statements: &[
                        "CREATE TABLE notes (id TEXT)",
                        "CREATE INDEX notes_id ON notes (id)"
                    ],
                }],
                search: search::render
            }
        }
        .to_string()
    );
}

#[test]
fn a_dialect_with_a_skipped_migration_is_not_filled() {
    let sqlite = folder("sqlite", &[], &[("0001_notes", TABLES)]);

    assert!(filled(&sqlite, &[]).is_err());
}

#[test]
fn a_dialect_takes_its_folders_and_then_the_other_fields() {
    let read: Dialect = parse_quote!("sqlite", "turso", search: search::render);

    let folders: Vec<String> = read.folders.iter().map(LitStr::value).collect();
    assert_eq!(folders, ["sqlite", "turso"]);
    let rest: Vec<String> = read
        .rest
        .iter()
        .map(|field| field.to_token_stream().to_string())
        .collect();
    assert_eq!(rest, [quote!(search: search::render).to_string()]);
}

#[test]
fn a_dialect_without_a_folder_is_refused() {
    let read: Dialect = parse_quote!(search: search::render);

    assert_eq!(
        refusal(expand(&read)),
        "`statements!` takes the folders to read"
    );
}

#[test]
fn a_folder_that_does_not_exist_is_refused_by_its_path() {
    let message = refusal(Folder::read(&LitStr::new("absent", Span::call_site())));

    assert!(
        message.starts_with("sql/absent cannot be read: "),
        "{message}"
    );
}
